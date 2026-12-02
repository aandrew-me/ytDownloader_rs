//! Lightweight `gpui::http_client::HttpClient` backed by OS `curl` for fetching remote thumbnails.

use std::future::Future;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use gpui_kit::Result;
use gpui_kit::http_client::http::{HeaderValue, Request, Response, StatusCode};
use gpui_kit::http_client::{AsyncBody, HttpClient, RedirectPolicy, Url};

type BoxHttpFuture = Pin<Box<dyn Future<Output = Result<Response<AsyncBody>>> + Send>>;

const MAX_THUMBNAIL_BYTES: usize = 10 * 1024 * 1024;
const DEFAULT_TIMEOUT_SECS: u64 = 15;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProxyPolicy {
    Direct,
    Auto,
    Use(String),
}

static PROXY_POLICY: OnceLock<RwLock<ProxyPolicy>> = OnceLock::new();

fn proxy_lock() -> &'static RwLock<ProxyPolicy> {
    PROXY_POLICY.get_or_init(|| RwLock::new(ProxyPolicy::Auto))
}

/// Updates the active proxy policy used by `CurlHttpClient` for subsequent image fetches.
pub fn set_proxy_policy(proxy_mode: &str, effective_proxy: Option<String>) {
    let next = match (proxy_mode, effective_proxy) {
        (_, Some(p)) => ProxyPolicy::Use(p),
        ("none", None) => ProxyPolicy::Direct,
        _ => ProxyPolicy::Auto,
    };
    if let Ok(mut guard) = proxy_lock().write() {
        *guard = next;
    }
}

fn current_proxy_policy() -> ProxyPolicy {
    proxy_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or(ProxyPolicy::Auto)
}

/// Formats a proxy URL for `curl --proxy`, using `socks5h://` so DNS also routes via SOCKS5.
fn format_curl_proxy(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("socks5://") {
        format!("socks5h://{rest}")
    } else {
        raw.to_string()
    }
}

/// Minimal HTTP(S) client for `gpui::img` URLs using system `curl`.
pub struct CurlHttpClient;

fn is_allowed_http_uri(uri: &str) -> bool {
    uri.starts_with("http://") || uri.starts_with("https://")
}

impl HttpClient for CurlHttpClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        None
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(&self, req: Request<AsyncBody>) -> BoxHttpFuture {
        let uri = req.uri().to_string();
        let follow = !matches!(
            req.extensions().get::<RedirectPolicy>(),
            Some(RedirectPolicy::NoFollow)
        );
        let timeout_secs = req
            .extensions()
            .get::<gpui_kit::http_client::RequestTimeout>()
            .map_or(DEFAULT_TIMEOUT_SECS, |t| t.0.as_secs().max(1));

        if !is_allowed_http_uri(&uri) {
            return Box::pin(async move {
                Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("Unsupported image URL scheme: {uri}"),
                )
                .into())
            });
        }

        let proxy = current_proxy_policy();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let result = fetch_with_curl(&uri, follow, timeout_secs, &proxy);
            let _ = tx.send_blocking(result);
        });

        Box::pin(async move {
            rx.recv().await.map_err(|e| {
                std::io::Error::other(format!("Thumbnail HTTP worker dropped: {e}"))
            })?
        })
    }
}

fn fetch_with_curl(
    uri: &str,
    follow: bool,
    timeout_secs: u64,
    proxy: &ProxyPolicy,
) -> Result<Response<AsyncBody>> {
    let (status, bytes) = fetch_bytes(uri, follow, timeout_secs, proxy)?;
    Ok(Response::builder().status(status).body(AsyncBody::from(bytes))?)
}

/// Fetch a notification thumbnail on a background worker using the same proxy as the UI.
pub fn fetch_notification_thumbnail(url: &str) -> Option<Vec<u8>> {
    let url = url.trim();
    if !is_allowed_http_uri(url) {
        return None;
    }
    let (status, bytes) = fetch_bytes(url, true, 5, &current_proxy_policy()).ok()?;
    status.is_success().then_some(bytes)
}

fn fetch_bytes(
    uri: &str,
    follow: bool,
    timeout_secs: u64,
    proxy: &ProxyPolicy,
) -> Result<(StatusCode, Vec<u8>)> {
    let mut cmd = std::process::Command::new("curl");
    cmd.args([
        "-fsS",
        "--max-time",
        &timeout_secs.to_string(),
        "--max-filesize",
        &MAX_THUMBNAIL_BYTES.to_string(),
        "--proto",
        "=http,https",
        "--proto-redir",
        "=http,https",
    ]);
    if follow {
        cmd.arg("-L");
    }
    match proxy {
        ProxyPolicy::Direct => {
            cmd.args(["--noproxy", "*"]);
        }
        ProxyPolicy::Use(url) => {
            cmd.args(["--proxy", &format_curl_proxy(url)]);
        }
        ProxyPolicy::Auto => {}
    }
    cmd.args(["--", uri])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let out = cmd.output()?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if stderr.is_empty() {
            format!("curl exited with {}", out.status)
        } else {
            stderr
        };
        return Ok((StatusCode::BAD_GATEWAY, msg.into_bytes()));
    }

    if out.stdout.len() > MAX_THUMBNAIL_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Thumbnail exceeds 10 MB size limit",
        )
        .into());
    }

    let _ = Duration::from_secs(timeout_secs);
    Ok((StatusCode::OK, out.stdout))
}

#[cfg(test)]
mod tests {
    use super::{ProxyPolicy, current_proxy_policy, format_curl_proxy, is_allowed_http_uri, set_proxy_policy};

    #[test]
    fn allows_only_http_and_https() {
        assert!(is_allowed_http_uri("https://i.ytimg.com/vi/abc/hqdefault.jpg"));
        assert!(is_allowed_http_uri("http://example.com/thumb.png"));
        assert!(!is_allowed_http_uri("file:///C:/Windows/win.ini"));
        assert!(!is_allowed_http_uri("javascript:alert(1)"));
    }

    #[test]
    fn updates_proxy_policy_and_formats_socks5h() {
        set_proxy_policy("custom", Some("socks5://127.0.0.1:1080".into()));
        assert_eq!(
            current_proxy_policy(),
            ProxyPolicy::Use("socks5://127.0.0.1:1080".into())
        );
        assert_eq!(format_curl_proxy("socks5://127.0.0.1:1080"), "socks5h://127.0.0.1:1080");
        assert_eq!(format_curl_proxy("http://127.0.0.1:7890"), "http://127.0.0.1:7890");

        set_proxy_policy("none", None);
        assert_eq!(current_proxy_policy(), ProxyPolicy::Direct);
    }
}
