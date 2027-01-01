//! One explicitly granted, current-site download from the private embedded browser.
//! Only the native BrowserView's URL-scoped result enters this module.
use std::{
    path::Path,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use ytdownloader_core::{
    config::{PreparedCookieArgs, cookie_input_directory},
    ytdlp::{CancelHandle, YtdlError},
};

pub(crate) const GRANT_TTL: Duration = Duration::from_secs(15 * 60);
pub(crate) const GRANT_REQUIRED: &str = "The embedded browser download permission has expired or was cleared. Return to Browser to authorize it again.";
pub(crate) const GRANT_PREPARE_FAILED: &str =
    "Could not prepare the embedded browser session for download.";
pub(crate) const GRANT_CHAPTERS: &str = "Embedded browser permission is for one download. Select a single video, audio, subtitles or range.";
const MAX_JAR_BYTES: usize = 64 * 1024;

/// No external browser store is accepted. BrowserView owns the private authority.
pub(crate) struct SessionAuthority {
    pub(crate) media_active: Arc<std::sync::atomic::AtomicBool>,
    inner: Mutex<Authority>,
}
struct Authority {
    closed: bool,
    grants: Vec<Weak<Mutex<Grant>>>,
}

#[derive(Clone)]
pub(crate) struct EmbeddedCookieGrant(Arc<Mutex<Grant>>);
struct Grant {
    url: String,
    rows: Vec<u8>,
    deadline: Instant,
    cookie_expiry: Option<u64>,
    revoked: bool,
    job: Option<u64>,
    active: Option<CancelHandle>,
    #[cfg(test)]
    test_input_directory: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GrantError {
    NotEligible,
    Expired,
}
impl std::fmt::Debug for EmbeddedCookieGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EmbeddedCookieGrant([private])")
    }
}

fn wipe(bytes: &mut Vec<u8>) {
    bytes.fill(0);
    std::hint::black_box(&bytes);
    bytes.clear();
}

impl Drop for Grant {
    fn drop(&mut self) {
        wipe(&mut self.rows);
    }
}
impl Grant {
    fn revoke(&mut self) -> Option<CancelHandle> {
        self.revoked = true;
        wipe(&mut self.rows);
        self.active.take()
    }
    fn valid(&self, url: &str) -> bool {
        !self.revoked
            && !self.rows.is_empty()
            && Instant::now() < self.deadline
            && self.cookie_expiry.is_none_or(|expiry| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .is_ok_and(|now| now.as_secs() < expiry)
            })
            && canonical(url).as_deref() == Some(&self.url)
    }
}

pub(crate) fn canonical(url: &str) -> Option<String> {
    let mut url = crate::browser_view::web_url(url)?;
    if url.scheme() != "https" {
        return None;
    }
    url.set_fragment(None);
    Some(url.to_string())
}

impl SessionAuthority {
    pub(crate) fn new() -> Self {
        Self {
            media_active: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            inner: Mutex::new(Authority {
                closed: false,
                grants: Vec::new(),
            }),
        }
    }

    #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
    pub(crate) fn capture(
        &self,
        page: &str,
        cookies: Vec<wry::cookie::Cookie<'static>>,
    ) -> Result<EmbeddedCookieGrant, GrantError> {
        let url = canonical(page).ok_or(GrantError::NotEligible)?;
        let (rows, expiry) = scoped_rows(&url, cookies)?;
        self.grant(url, rows, expiry)
    }

    fn grant(
        &self,
        url: String,
        mut rows: Vec<u8>,
        cookie_expiry: Option<u64>,
    ) -> Result<EmbeddedCookieGrant, GrantError> {
        let Ok(mut authority) = self.inner.lock() else {
            wipe(&mut rows);
            return Err(GrantError::Expired);
        };
        if authority.closed {
            wipe(&mut rows);
            return Err(GrantError::Expired);
        }
        let grant = EmbeddedCookieGrant(Arc::new(Mutex::new(Grant {
            url,
            rows,
            deadline: Instant::now() + GRANT_TTL,
            cookie_expiry,
            revoked: false,
            job: None,
            active: None,
            #[cfg(test)]
            test_input_directory: None,
        })));
        authority.grants.retain(|g| g.strong_count() > 0);
        authority.grants.push(Arc::downgrade(&grant.0));
        Ok(grant)
    }

    /// The current guest's Clear action invalidates only its own grants.
    pub(crate) fn revoke(&self) {
        self.media_active
            .store(false, std::sync::atomic::Ordering::Release);
        if let Ok(mut authority) = self.inner.lock() {
            authority.closed = true;
            for weak in authority.grants.drain(..) {
                if let Some(grant) = weak.upgrade() {
                    revoke_grant(&grant);
                }
            }
        }
    }
}

fn revoke_grant(grant: &Mutex<Grant>) {
    let active = grant.lock().ok().and_then(|mut g| g.revoke());
    if let Some(cancel) = active {
        cancel.cancel();
    }
}

impl EmbeddedCookieGrant {
    pub(crate) fn valid(&self, url: &str) -> bool {
        self.0.lock().is_ok_and(|g| g.valid(url))
    }
    pub(crate) fn valid_preview(&self, url: &str) -> bool {
        self.0
            .lock()
            .is_ok_and(|g| g.valid(url) && g.job.is_none() && g.active.is_none())
    }

    /// Only one confirmed download may take ownership of this preview grant.
    pub(crate) fn claim(&self, url: &str, id: u64) -> bool {
        let Ok(mut g) = self.0.lock() else {
            return false;
        };
        if !g.valid(url) || g.job.is_some() || g.active.is_some() {
            return false;
        }
        g.job = Some(id);
        true
    }

    pub(crate) fn revoke(&self) {
        revoke_grant(&self.0);
    }

    pub(crate) fn expiry_action(&self) -> impl FnOnce() + Send + 'static {
        let weak = Arc::downgrade(&self.0);
        move || {
            if let Some(grant) = weak.upgrade() {
                // Expiry closes future prepares and wipes the pending memory,
                // but an already-authorized subprocess may finish normally.
                if let Ok(mut g) = grant.lock() {
                    g.revoked = true;
                    wipe(&mut g.rows);
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn set_test_directory(&self, directory: std::path::PathBuf) {
        self.0.lock().unwrap().test_input_directory = Some(directory);
    }

    pub(crate) fn prepare(
        &self,
        url: &str,
        job: Option<u64>,
        cancel: &CancelHandle,
    ) -> Result<ProcessCookies, YtdlError> {
        #[cfg(test)]
        let override_directory = self
            .0
            .lock()
            .ok()
            .and_then(|g| g.test_input_directory.clone());
        #[cfg(test)]
        if let Some(directory) = override_directory {
            return self.prepare_in(url, job, cancel, &directory);
        }
        self.prepare_in(url, job, cancel, &cookie_input_directory())
    }

    fn prepare_in(
        &self,
        url: &str,
        job: Option<u64>,
        cancel: &CancelHandle,
        directory: &Path,
    ) -> Result<ProcessCookies, YtdlError> {
        let mut grant = self
            .0
            .lock()
            .map_err(|_| YtdlError::ProcessFailed(GRANT_REQUIRED.into()))?;
        if !grant.valid(url) || grant.job != job || grant.active.is_some() {
            return Err(YtdlError::ProcessFailed(GRANT_REQUIRED.into()));
        }
        let cookies = PreparedCookieArgs::embedded_in(directory, &grant.rows)
            .map_err(|_| YtdlError::ProcessFailed(GRANT_PREPARE_FAILED.into()))?;
        // Register before releasing the lock. Clear cancels even a child
        // that is about to spawn, and CancelHandle refuses cancelled spawns.
        grant.active = Some(cancel.clone());
        Ok(ProcessCookies {
            cookies,
            grant: self.clone(),
        })
    }
}

/// A scoped worker owns the only temporary-file reference, not the queue or UI.
pub(crate) struct ProcessCookies {
    pub(crate) cookies: PreparedCookieArgs,
    grant: EmbeddedCookieGrant,
}
impl Drop for ProcessCookies {
    fn drop(&mut self) {
        // Drop the input before letting another worker prepare the same grant.
        self.cookies = Default::default();
        if let Ok(mut g) = self.grant.0.lock() {
            g.active = None;
        }
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
pub(crate) fn media_cookies(
    page: &str,
    cookies: Vec<wry::cookie::Cookie<'static>>,
) -> Option<ytdownloader_core::media::CookieLookup> {
    let source = url::Url::parse(&canonical(page)?).ok()?.origin();
    let (mut rows, expiry) = scoped_rows(page, cookies).ok()?;
    let mut values = Vec::new();
    for row in rows.split(|&v| v == b'\n') {
        let fields: Vec<_> = row.split(|&v| v == b'\t').collect();
        if let [_, _, path, _, _, name, value] = fields.as_slice() {
            values.push((
                String::from_utf8_lossy(path).into_owned(),
                format!(
                    "{}={}",
                    String::from_utf8_lossy(name),
                    String::from_utf8_lossy(value)
                ),
            ));
        }
    }
    wipe(&mut rows);
    values.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
    let deadline = Instant::now() + GRANT_TTL;
    Some(Arc::new(move |url| {
        if url.origin() != source
            || Instant::now() >= deadline
            || expiry.is_some_and(|t| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(true, |now| now.as_secs() >= t)
            })
        {
            return None;
        }
        let header = values
            .iter()
            .filter(|(path, _)| path_matches(url.path(), path))
            .map(|(_, value)| value.as_str())
            .collect::<Vec<_>>()
            .join("; ");
        (!header.is_empty()).then_some(header)
    }))
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn scoped_rows(
    page: &str,
    cookies: Vec<wry::cookie::Cookie<'static>>,
) -> Result<(Vec<u8>, Option<u64>), GrantError> {
    let url = url::Url::parse(page).map_err(|_| GrantError::NotEligible)?;
    let host = url.host_str().ok_or(GrantError::NotEligible)?;
    // Cookie domains on IP addresses or other ambiguous authority forms are not supported.
    if url.domain().is_none() {
        return Err(GrantError::NotEligible);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| GrantError::NotEligible)?
        .as_secs();
    let mut rows = b"# Netscape HTTP Cookie File\n".to_vec();
    let mut count = 0;
    let mut first_expiry: Option<u64> = None;
    let mut identities = std::collections::HashSet::new();
    for cookie in cookies {
        let (Some(domain), Some(path)) = (cookie.domain(), cookie.path()) else {
            continue;
        };
        // Native URL-specific selection is the authority for parent-domain
        // eligibility; recheck the label boundary and then narrow every row to
        // the selected host, never to its parent or siblings. Wry's cookie type
        // normalizes leading dots so the output must not infer host-only intent.
        if !domain_matches(host, domain)
            || cookie.partitioned() == Some(true)
            || !path.starts_with('/')
            || !path_matches(url.path(), path)
            || !cookie_token(cookie.name())
            || !cookie_value(cookie.value())
            || [domain, path, cookie.name(), cookie.value()]
                .iter()
                .any(|s| s.chars().any(char::is_control))
        {
            continue;
        }
        let expiry = match cookie.expires_datetime() {
            Some(expiry) => {
                let ts = expiry.unix_timestamp();
                if ts <= 0 || ts as u64 <= now {
                    continue;
                }
                ts as u64
            }
            // yt-dlp interprets Netscape zero expiration as session-only.
            None => 0,
        };
        // Flattening parent and host cookies can collapse their browser
        // identities in yt-dlp. Refuse ambiguous names rather than silently
        // choosing an unrelated session value.
        if !identities.insert((path.to_owned(), cookie.name().to_owned())) {
            wipe(&mut rows);
            return Err(GrantError::NotEligible);
        }
        if expiry != 0 {
            first_expiry = Some(first_expiry.map_or(expiry, |old| old.min(expiry)));
        }
        use std::io::Write as _;
        let prefix = if cookie.http_only() == Some(true) {
            "#HttpOnly_"
        } else {
            ""
        };
        let row_length = prefix.len()
            + host.len()
            + path.len()
            + cookie.name().len()
            + cookie.value().len()
            + 40;
        if rows.len().saturating_add(row_length) > MAX_JAR_BYTES {
            wipe(&mut rows);
            return Err(GrantError::NotEligible);
        }
        // Secure=TRUE is an intentional narrowing even when an HTTPS site
        // returned a non-Secure cookie. Never attach credentials to HTTP.
        let _ = writeln!(
            rows,
            "{prefix}{host}\tFALSE\t{path}\tTRUE\t{expiry}\t{}\t{}",
            cookie.name(),
            cookie.value()
        );
        count += 1;
    }
    if count == 0 {
        Err(GrantError::NotEligible)
    } else {
        Ok((rows, first_expiry))
    }
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn cookie_token(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn cookie_value(value: &str) -> bool {
    value
        .bytes()
        .all(|c| matches!(c, 0x21 | 0x23..=0x2b | 0x2d..=0x3a | 0x3c..=0x5b | 0x5d..=0x7e))
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn domain_matches(host: &str, domain: &str) -> bool {
    let domain = domain
        .strip_prefix('.')
        .unwrap_or(domain)
        .to_ascii_lowercase();
    if domain.is_empty()
        || domain.split('.').any(|label| {
            label.is_empty()
                || !label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return false;
    }
    host.eq_ignore_ascii_case(&domain)
        || (domain.contains('.')
            && host
                .to_ascii_lowercase()
                .strip_suffix(&domain)
                .is_some_and(|prefix| prefix.ends_with('.')))
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
fn path_matches(request: &str, cookie: &str) -> bool {
    request == cookie
        || request
            .strip_prefix(cookie)
            .is_some_and(|suffix| cookie.ends_with('/') || suffix.starts_with('/'))
}

#[cfg(all(test, any(target_os = "linux", windows, target_os = "macos")))]
mod tests {
    use super::*;
    use wry::cookie::Cookie;

    const PAGE: &str = "https://www.example.test/watch/item";
    fn cookie(name: &'static str, domain: &'static str, path: &'static str) -> Cookie<'static> {
        Cookie::build((name, "synthetic"))
            .domain(domain)
            .path(path)
            .secure(true)
            .http_only(true)
            .build()
    }

    #[test]
    fn media_cookie_redirect_scope() {
        let lookup = media_cookies(
            "https://www.example.test/watch/clip",
            vec![cookie("exact", "www.example.test", "/watch")],
        )
        .unwrap();
        for path in [
            "https://www.example.test/watchlist",
            "https://other.example.test/watch",
            "http://www.example.test/watch",
            "https://www.example.test:8443/watch",
        ] {
            assert!(lookup(&url::Url::parse(path).unwrap()).is_none());
        }
        assert!(
            lookup(&url::Url::parse("https://www.example.test/watch/segment").unwrap()).is_some()
        );
    }

    #[test]
    fn embedded_cookie_scope_narrows_and_rejects_unmatched_rows() {
        let partitioned = Cookie::build(("partitioned", "synthetic"))
            .domain("www.example.test")
            .path("/")
            .partitioned(true)
            .build();
        let expired = Cookie::build(("expired", "synthetic"))
            .domain("www.example.test")
            .path("/")
            .expires(wry::cookie::time::OffsetDateTime::UNIX_EPOCH)
            .build();
        let malformed = Cookie::build(("malformed\nname", "synthetic"))
            .domain("www.example.test")
            .path("/")
            .build();
        let (rows, expiry) = scoped_rows(
            PAGE,
            vec![
                cookie("exact", "www.example.test", "/"),
                cookie("parent", ".example.test", "/watch"),
                cookie("boundary", "ample.test", "/"),
                cookie("other", "other.test", "/"),
                cookie("other_path", "www.example.test", "/login"),
                cookie("bad_path_boundary", "www.example.test", "/wat"),
                partitioned,
                expired,
                malformed,
            ],
        )
        .unwrap();
        let text = std::str::from_utf8(&rows).unwrap();
        assert!(text.contains("#HttpOnly_www.example.test\tFALSE\t/\tTRUE\t0\texact\tsynthetic"));
        assert!(
            text.contains("#HttpOnly_www.example.test\tFALSE\t/watch\tTRUE\t0\tparent\tsynthetic")
        );
        assert_eq!(text.lines().count(), 3);
        assert!(expiry.is_none());
        assert!(
            scoped_rows(
                PAGE,
                vec![
                    cookie("same", "www.example.test", "/"),
                    cookie("same", "example.test", "/"),
                ]
            )
            .is_err()
        );
        let authority = SessionAuthority::new();
        assert!(
            authority
                .capture(
                    "http://www.example.test/watch",
                    vec![cookie("exact", "www.example.test", "/")]
                )
                .is_err()
        );
    }

    #[test]
    fn embedded_cookie_grant_one_job_revoke_and_expiry() {
        let temp = tempfile::tempdir().unwrap();
        let inputs = temp.path().join("inputs");
        let authority = SessionAuthority::new();
        let grant = authority
            .capture(PAGE, vec![cookie("exact", "www.example.test", "/")])
            .unwrap();
        let cancel = CancelHandle::new();
        assert!(
            grant
                .prepare_in("https://other.example.test/watch", None, &cancel, &inputs)
                .is_err()
        );
        let preview = grant.prepare_in(PAGE, None, &cancel, &inputs).unwrap();
        let preview_path = std::path::PathBuf::from(&preview.cookies[2]);
        assert!(preview_path.exists());
        assert!(!grant.claim(PAGE, 1));
        drop(preview);
        assert!(!preview_path.exists());

        assert!(grant.claim(PAGE, 1));
        assert!(!grant.claim(PAGE, 2));
        assert!(grant.prepare_in(PAGE, Some(2), &cancel, &inputs).is_err());
        let first = grant.prepare_in(PAGE, Some(1), &cancel, &inputs).unwrap();
        let first_path = std::path::PathBuf::from(&first.cookies[2]);
        drop(first);
        assert!(!first_path.exists());
        let resumed = grant.prepare_in(PAGE, Some(1), &cancel, &inputs).unwrap();
        let resumed_path = std::path::PathBuf::from(&resumed.cookies[2]);
        assert_ne!(resumed_path, first_path);
        grant.expiry_action()();
        assert!(
            !cancel.is_cancelled(),
            "TTL doesn't cancel active approved worker"
        );
        assert!(
            resumed_path.exists(),
            "worker owns file until its process exits"
        );
        drop(resumed);
        assert!(!resumed_path.exists());
        assert!(grant.prepare_in(PAGE, Some(1), &cancel, &inputs).is_err());

        let next = authority
            .capture(PAGE, vec![cookie("exact", "www.example.test", "/")])
            .unwrap();
        let fresh_cancel = CancelHandle::new();
        let active = next.prepare_in(PAGE, None, &fresh_cancel, &inputs).unwrap();
        let active_path = std::path::PathBuf::from(&active.cookies[2]);
        let independent = SessionAuthority::new()
            .capture(PAGE, vec![cookie("exact", "www.example.test", "/")])
            .unwrap();
        authority.revoke();
        assert!(fresh_cancel.is_cancelled());
        assert!(
            independent.valid(PAGE),
            "Clear only revokes its guest authority"
        );
        drop(active);
        assert!(!active_path.exists());
        assert!(!next.valid(PAGE));
        assert!(
            authority
                .capture(PAGE, vec![cookie("exact", "www.example.test", "/")])
                .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn embedded_cookie_worker_consumes_scoped_jar_then_removes_it() {
        use std::{fs, os::unix::fs::PermissionsExt};
        use ytdownloader_core::{binaries::BinaryPaths, ytdlp::fetch_metadata_with_cancel};
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("yt-dlp");
        let marker = temp.path().join("consumed");
        fs::write(
            &executable,
            r#"#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do
  if [ "$1" = "--cookies" ]; then
    shift
    grep -q 'exact.*synthetic' "$1"
    if grep -q unrelated "$1"; then exit 13; fi
    printf '%s' "$1" > "${0%/*}/consumed"
  fi
  shift
done
printf '%s\n' '{"id":"fixture","title":"fixture"}'
"#,
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let authority = SessionAuthority::new();
        let grant = authority
            .capture(
                PAGE,
                vec![
                    cookie("exact", "www.example.test", "/"),
                    cookie("unrelated", "example.invalid", "/"),
                ],
            )
            .unwrap();
        let cancel = CancelHandle::new();
        let binaries = BinaryPaths {
            yt_dlp: Some(executable),
            ..Default::default()
        };
        let inputs = temp.path().join("inputs");
        {
            let input = grant.prepare_in(PAGE, None, &cancel, &inputs).unwrap();
            let meta =
                fetch_metadata_with_cancel(&binaries, PAGE, None, &input.cookies, None, &cancel)
                    .unwrap();
            assert_eq!(meta.title, "fixture");
        }
        let consumed = fs::read_to_string(marker).unwrap();
        assert!(!std::path::Path::new(&consumed).exists());
        assert_eq!(fs::read_dir(inputs).unwrap().count(), 0);
    }
}
