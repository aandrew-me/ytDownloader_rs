//! Coalesce high-rate progress before it reaches GPUI, not after queueing it.

use std::time::{Duration, Instant};

use ytdownloader_core::ytdlp::ProgressEvent;

const MIN_INTERVAL: Duration = Duration::from_millis(100);
pub(crate) const WORKER_CHANNEL_CAPACITY: usize = 16;

#[derive(Default)]
pub(crate) struct ProgressThrottle {
    last_emit: Option<Instant>,
    pending: Option<ProgressEvent>,
    phase: Option<&'static str>,
}

impl ProgressThrottle {
    pub(crate) fn push(&mut self, event: ProgressEvent, mut emit: impl FnMut(ProgressEvent)) {
        let now = Instant::now();
        let phase = ordinary_phase(&event);
        if phase.is_none() || phase != self.phase {
            self.flush(&mut emit);
            emit(event);
            self.last_emit = Some(now);
        } else if self
            .last_emit
            .is_none_or(|last| now.duration_since(last) >= MIN_INTERVAL)
        {
            // The new progress is newer than any pending sample.
            self.pending = None;
            emit(event);
            self.last_emit = Some(now);
        } else {
            self.pending = Some(event);
        }
        self.phase = phase;
    }

    pub(crate) fn flush(&mut self, mut emit: impl FnMut(ProgressEvent)) {
        if let Some(event) = self.pending.take() {
            emit(event);
        }
        self.phase = None;
    }
}

fn ordinary_phase(event: &ProgressEvent) -> Option<&'static str> {
    if event.detected_path.is_some() || event.percent.is_some_and(|percent| percent >= 100.0) {
        return None;
    }
    let status = event.status.as_deref()?;
    ["Downloading ", "Compressing", "Trimming"]
        .into_iter()
        .find(|phase| status.starts_with(phase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_latest_ordinary_sample_and_preserves_phase_transitions() {
        let mut throttle = ProgressThrottle::default();
        let mut events = Vec::new();
        for pct in 1..=4 {
            throttle.push(
                ProgressEvent {
                    percent: Some(pct as f32),
                    status: Some(format!("Downloading {pct}%")),
                    ..Default::default()
                },
                |event| events.push(event),
            );
            throttle.last_emit = Some(Instant::now());
        }
        throttle.push(
            ProgressEvent {
                status: Some("Merging formats...".into()),
                ..Default::default()
            },
            |event| events.push(event),
        );
        throttle.flush(|event| events.push(event));
        assert_eq!(
            events
                .iter()
                .map(|event| event.status.as_deref())
                .collect::<Vec<_>>(),
            [
                Some("Downloading 1%"),
                Some("Downloading 4%"),
                Some("Merging formats...")
            ]
        );
    }
}
