//! Command-line argument parsing and filtering for yt-dlp.

use std::collections::HashSet;
use std::sync::LazyLock;

static PLAYLIST_BLOCKED_FLAGS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "-o",
        "--output",
        "--no-playlist",
        "--yes-playlist",
        "-I",
        "--playlist-items",
        "--playlist-start",
        "--playlist-end",
        "--playlist-reverse",
        "--playlist-random",
    ])
});

static PLAYLIST_PARAM_FLAGS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    HashSet::from([
        "-o",
        "--output",
        "-I",
        "--playlist-items",
        "--playlist-start",
        "--playlist-end",
    ])
});

/// Splits a raw custom-arguments string into argv tokens, respecting single quotes,
/// double quotes, and backslash escapes (preserving Windows paths).
pub fn parse_custom_args(input: &str) -> Vec<String> {
    if input.is_empty() {
        return Vec::new();
    }

    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut has_token = false;
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];

        if ch == '\\' {
            let next = chars.get(i + 1).copied();
            if in_single {
                current.push(ch);
                has_token = true;
            } else if in_double {
                if matches!(next, Some('"' | '\\')) {
                    current.push(next.expect("checked Some"));
                    i += 1;
                    has_token = true;
                } else {
                    current.push(ch);
                    has_token = true;
                }
            } else if let Some(n) = next
                && (n == '"' || n == '\'' || n == '\\' || n.is_whitespace())
            {
                current.push(n);
                i += 1;
                has_token = true;
            } else {
                current.push(ch);
                has_token = true;
            }
            i += 1;
            continue;
        }

        if ch == '\'' && !in_double {
            in_single = !in_single;
            has_token = true;
            i += 1;
            continue;
        }

        if ch == '"' && !in_single {
            in_double = !in_double;
            has_token = true;
            i += 1;
            continue;
        }

        if ch.is_whitespace() && !in_single && !in_double {
            if has_token {
                tokens.push(std::mem::take(&mut current));
                has_token = false;
            }
            i += 1;
            continue;
        }

        current.push(ch);
        has_token = true;
        i += 1;
    }

    if has_token {
        tokens.push(current);
    }

    tokens
}

/// Filters out yt-dlp flags that conflict with playlist batch directory/range control.
pub fn filter_playlist_args(args: &[String]) -> Vec<String> {
    let mut safe_args = Vec::with_capacity(args.len());
    let mut i = 0;

    while i < args.len() {
        let arg = &args[i];
        let flag_name = arg.split('=').next().unwrap_or(arg.as_str());

        let is_short_attached = !arg.starts_with("--")
            && (arg.starts_with("-o") || arg.starts_with("-I"))
            && arg.len() > 2;

        if PLAYLIST_BLOCKED_FLAGS.contains(flag_name) || is_short_attached {
            if PLAYLIST_PARAM_FLAGS.contains(flag_name)
                && !arg.contains('=')
                && !is_short_attached
                && i + 1 < args.len()
                && !args[i + 1].starts_with('-')
            {
                i += 1;
            }
            i += 1;
            continue;
        }

        safe_args.push(arg.clone());
        i += 1;
    }

    safe_args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_empty_and_whitespace() {
        assert!(parse_custom_args("").is_empty());
        assert!(parse_custom_args("   \n\t  ").is_empty());
    }

    #[test]
    fn parses_spaces_and_quotes() {
        assert_eq!(
            parse_custom_args(r#"--sponsorblock-remove "sponsor, intro" --match-title "my video""#),
            vec!["--sponsorblock-remove", "sponsor, intro", "--match-title", "my video"]
        );
        assert_eq!(
            parse_custom_args("--cookies-from-browser 'chrome:Profile 1' --flag"),
            vec!["--cookies-from-browser", "chrome:Profile 1", "--flag"]
        );
        assert_eq!(
            parse_custom_args(r#"--output="%(channel)s/%(title)s.%(ext)s""#),
            vec!["--output=%(channel)s/%(title)s.%(ext)s"]
        );
    }

    #[test]
    fn preserves_windows_paths_and_escaped_quotes() {
        assert_eq!(
            parse_custom_args(r#"--add-header "Authorization: Bearer \"token\"""#),
            vec!["--add-header", r#"Authorization: Bearer "token""#]
        );
        assert_eq!(
            parse_custom_args(r#"--cookies C:\Users\me\cookies.txt -P "D:\Videos\My Downloads""#),
            vec!["--cookies", r"C:\Users\me\cookies.txt", "-P", r"D:\Videos\My Downloads"]
        );
        assert_eq!(
            parse_custom_args(r"'C:\Program Files\yt\cookies.txt'"),
            vec![r"C:\Program Files\yt\cookies.txt"]
        );
        assert_eq!(
            parse_custom_args(r"my\ video.mp4 --flag"),
            vec!["my video.mp4", "--flag"]
        );
    }

    #[test]
    fn filters_playlist_args_matching_js_tests() {
        let input: Vec<String> = [
            "--no-check-certificates",
            "-o",
            "%(title)s.%(ext)s",
            "--sponsorblock-remove",
            "all",
            "--no-playlist",
            "-I",
            "1:5",
            "--throttled-rate",
            "100K",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(
            filter_playlist_args(&input),
            vec!["--no-check-certificates", "--sponsorblock-remove", "all", "--throttled-rate", "100K"]
        );

        let attached: Vec<String> = [
            "-o%(title)s.%(ext)s",
            "-I1:5",
            "-i",
            "--ignore-errors",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        assert_eq!(filter_playlist_args(&attached), vec!["-i", "--ignore-errors"]);
    }
}
