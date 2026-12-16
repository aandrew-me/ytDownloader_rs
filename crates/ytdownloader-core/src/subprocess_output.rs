//! Bounded streaming diagnostics from tools that may produce arbitrary output.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};

const MAX_LINE_BYTES: usize = 64 * 1024;
const TAIL_BYTES: usize = 32 * 1024;

/// Splits both FFmpeg's CR progress and traditional newline output. An overlong
/// record keeps only its prefix but the entire record is drained from the pipe.
pub(crate) fn lines(pipe: impl Read) -> impl Iterator<Item = String> {
    let mut pipe = BufReader::new(pipe);
    let mut bytes = Vec::new();
    std::iter::from_fn(move || {
        bytes.clear();
        let mut truncated = false;
        loop {
            let buffer = pipe.fill_buf().ok()?;
            if buffer.is_empty() {
                if bytes.is_empty() {
                    return None;
                }
                break;
            }
            let separator = buffer
                .iter()
                .position(|byte| matches!(*byte, b'\r' | b'\n'));
            let end = separator.unwrap_or(buffer.len());
            let retained = end.min(MAX_LINE_BYTES - bytes.len());
            bytes.extend_from_slice(&buffer[..retained]);
            truncated |= retained < end;
            pipe.consume(end + usize::from(separator.is_some()));
            if separator.is_some() && !bytes.is_empty() {
                break;
            }
        }
        let mut line = String::from_utf8_lossy(&bytes).into_owned();
        if truncated {
            line.push_str(" … [truncated]");
        }
        Some(line)
    })
}

/// A byte-capped tail of complete records. Preserve recent explicit errors
/// separately so a noisy shutdown cannot hide them.
#[derive(Default)]
pub(crate) struct DiagnosticTail {
    recent: Tail,
    errors: Tail,
}

impl DiagnosticTail {
    pub(crate) fn push(&mut self, line: &str) {
        self.recent.push(line);
        if line.trim_start().starts_with("ERROR:") {
            self.errors.push(line);
        }
    }

    pub(crate) fn into_text(self) -> String {
        let mut output = String::new();
        for line in &self.errors.lines {
            if !self.recent.lines.contains(line) && !output.lines().any(|old| old == line) {
                output.push_str(line);
                output.push('\n');
            }
        }
        for line in self.recent.lines {
            output.push_str(&line);
            output.push('\n');
        }
        output
    }
}

#[derive(Default)]
struct Tail {
    lines: VecDeque<String>,
    bytes: usize,
}

impl Tail {
    fn push(&mut self, line: &str) {
        let mut end = line.len().min(TAIL_BYTES - 1);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        let line = &line[..end];
        let size = line.len() + 1;
        while self.bytes + size > TAIL_BYTES {
            let Some(first) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= first.len() + 1;
        }
        self.lines.push_back(line.to_owned());
        self.bytes += size;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_cr_lf_and_drains_overlong_output() {
        let mut input = b"one\rtwo\r\nthree\n\n".to_vec();
        input.extend(std::iter::repeat_n(b'X', 2 * MAX_LINE_BYTES));
        input.extend(b"\rfinal");
        let records = lines(input.as_slice()).collect::<Vec<_>>();
        assert_eq!(&records[..3], &["one", "two", "three"]);
        assert!(records[3].ends_with("[truncated]"));
        assert_eq!(records[4], "final");
    }

    #[test]
    fn caps_utf8_and_preserves_a_recent_explicit_error() {
        let mut tail = DiagnosticTail::default();
        tail.push("ERROR: important");
        for _ in 0..100 {
            tail.push(&"界".repeat(900));
        }
        let text = tail.into_text();
        assert!(text.starts_with("ERROR: important\n"));
        assert!(text.len() <= 2 * TAIL_BYTES);
        let mut tail = DiagnosticTail::default();
        tail.push(&"🙂".repeat(TAIL_BYTES));
        assert!(tail.into_text().len() <= TAIL_BYTES);
    }
}
