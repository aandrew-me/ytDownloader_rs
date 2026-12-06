use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

const REQUEST: &str = ".ytdownloader-focus";
const CLAIMED: &str = ".ytdownloader-focus-claimed";
const MAX_TOKEN_BYTES: usize = 4096;

/// Publish a complete request in one rename. Concurrent launches can share one activation.
pub fn request(dir: &Path) -> io::Result<()> {
    #[cfg(windows)]
    windows_foreground::delegate(dir);

    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    let token = String::new();

    publish(dir, REQUEST, &token)
}

fn publish(dir: &Path, name: &str, value: &str) -> io::Result<()> {
    let mut pending = tempfile::NamedTempFile::new_in(dir)?;
    pending.write_all(value.as_bytes())?;
    pending
        .persist(dir.join(name))
        .map_err(|error| error.error)?;
    Ok(())
}

/// Claim the request before reading, so a new launch can publish while it is being handled.
pub fn take_request(dir: &Path) -> io::Result<Option<String>> {
    let claimed = dir.join(CLAIMED);
    match fs::rename(dir.join(REQUEST), &claimed) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    }

    let token = (|| {
        let mut token = Vec::new();
        File::open(&claimed)?
            .take(MAX_TOKEN_BYTES as u64 + 1)
            .read_to_end(&mut token)?;
        // A missing or unusable token still requests ordinary window activation.
        Ok(if token.len() <= MAX_TOKEN_BYTES {
            String::from_utf8(token).unwrap_or_default()
        } else {
            String::new()
        })
    })();
    let _ = fs::remove_file(claimed);
    token.map(Some)
}

#[cfg(windows)]
pub mod windows_foreground {
    use super::*;
    use std::path::PathBuf;
    use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

    const PID_FILE: &str = ".ytdownloader-focus-pid";

    pub struct PrimaryPid(PathBuf);

    impl PrimaryPid {
        pub fn publish(dir: &Path) -> io::Result<Self> {
            publish(dir, PID_FILE, &std::process::id().to_string())?;
            Ok(Self(dir.join(PID_FILE)))
        }
    }

    impl Drop for PrimaryPid {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    pub(super) fn delegate(dir: &Path) {
        if let Ok(value) = fs::read_to_string(dir.join(PID_FILE))
            && let Ok(pid) = value.parse::<u32>()
            && pid != 0
            && pid != u32::MAX
        {
            // Windows can grant the running app this launcher's foreground rights.
            let _ = unsafe { AllowSetForegroundWindow(pid) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consumes_only_the_latest_complete_request() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        assert_eq!(take_request(dir.path())?, None);
        publish(dir.path(), REQUEST, "first")?;
        publish(dir.path(), REQUEST, "second")?;
        assert_eq!(take_request(dir.path())?.as_deref(), Some("second"));
        assert_eq!(take_request(dir.path())?, None);
        publish(dir.path(), REQUEST, "")?;
        assert_eq!(take_request(dir.path())?.as_deref(), Some(""));
        Ok(())
    }
}
