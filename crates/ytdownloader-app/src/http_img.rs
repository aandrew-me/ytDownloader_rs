//! Lightweight `gpui::http_client::HttpClient` for fetching remote thumbnails.

use std::future::Future;
use std::pin::Pin;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

use gpui_kit::Result;
use gpui_kit::http_client::http::{HeaderValue, Request, Response, StatusCode};
use gpui_kit::http_client::{AsyncBody, HttpClient, RedirectPolicy, Url};
use ytdownloader_core::config::ProxyPolicy;
use ytdownloader_core::http::{self, Redirects};

type BoxHttpFuture = Pin<Box<dyn Future<Output = Result<Response<AsyncBody>>> + Send>>;

const MAX_THUMBNAIL_BYTES: u64 = 10 * 1024 * 1024;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

static PROXY_POLICY: OnceLock<RwLock<ProxyPolicy>> = OnceLock::new();

fn proxy_lock() -> &'static RwLock<ProxyPolicy> {
    PROXY_POLICY.get_or_init(|| RwLock::new(ProxyPolicy::System(None)))
}

/// Updates the active proxy policy used by `ThumbnailHttpClient` for subsequent image fetches.
pub fn set_proxy_policy(policy: ProxyPolicy) {
    if let Ok(mut guard) = proxy_lock().write() {
        *guard = policy;
    }
}

fn current_proxy_policy() -> ProxyPolicy {
    proxy_lock()
        .read()
        .map(|g| g.clone())
        .unwrap_or(ProxyPolicy::System(None))
}

/// Minimal HTTP(S) client for `gpui::img` URLs using the app HTTP transport.
pub struct ThumbnailHttpClient;

fn is_allowed_http_uri(uri: &str) -> bool {
    uri.starts_with("http://") || uri.starts_with("https://")
}

impl HttpClient for ThumbnailHttpClient {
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
        let timeout = req
            .extensions()
            .get::<gpui_kit::http_client::RequestTimeout>()
            .map_or(DEFAULT_TIMEOUT, |t| t.0.max(Duration::from_secs(1)));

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
            let result = fetch_thumbnail(&uri, follow, timeout, &proxy);
            let _ = tx.send_blocking(result);
        });

        Box::pin(async move {
            rx.recv()
                .await
                .map_err(|e| std::io::Error::other(format!("Thumbnail HTTP worker dropped: {e}")))?
        })
    }
}

fn fetch_thumbnail(
    uri: &str,
    follow: bool,
    timeout: Duration,
    proxy: &ProxyPolicy,
) -> Result<Response<AsyncBody>> {
    let (status, bytes) = fetch_bytes(uri, follow, timeout, proxy)?;
    Ok(Response::builder()
        .status(status)
        .body(AsyncBody::from(bytes))?)
}

/// Fetch a notification thumbnail on a background worker using the same proxy as the UI.
pub fn fetch_notification_thumbnail(url: &str) -> Option<Vec<u8>> {
    let url = url.trim();
    if !is_allowed_http_uri(url) {
        return None;
    }
    let (status, bytes) =
        fetch_bytes(url, true, Duration::from_secs(5), &current_proxy_policy()).ok()?;
    status.is_success().then_some(bytes)
}

/// Returns the HTTP status with an empty body for non-success responses.
fn fetch_bytes(
    uri: &str,
    follow: bool,
    timeout: Duration,
    proxy: &ProxyPolicy,
) -> Result<(StatusCode, Vec<u8>)> {
    let redirects = if follow {
        Redirects::HttpAndHttps
    } else {
        Redirects::None
    };
    let response = http::get(uri, proxy, redirects, timeout)?
        .send()
        .map_err(|e| e.without_url())?;
    let status = response.status();
    if !status.is_success() {
        return Ok((status, Vec::new()));
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_THUMBNAIL_BYTES)
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "Thumbnail exceeds 10 MB size limit",
        )
        .into());
    }
    Ok((status, http::read_limited(response, MAX_THUMBNAIL_BYTES)?))
}

#[cfg(test)]
mod tests {
    use super::is_allowed_http_uri;

    #[test]
    fn allows_only_http_and_https() {
        assert!(is_allowed_http_uri(
            "https://i.ytimg.com/vi/abc/hqdefault.jpg"
        ));
        assert!(is_allowed_http_uri("http://example.com/thumb.png"));
        assert!(!is_allowed_http_uri("file:///C:/Windows/win.ini"));
        assert!(!is_allowed_http_uri("javascript:alert(1)"));
    }
}
