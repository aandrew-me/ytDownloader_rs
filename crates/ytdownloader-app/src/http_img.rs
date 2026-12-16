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
type ThumbnailJob = Box<dyn FnOnce() + Send>;

const MAX_THUMBNAIL_BYTES: u64 = 10 * 1024 * 1024;
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);
const THUMBNAIL_WORKERS: usize = 4;
const QUEUE_CAPACITY: usize = THUMBNAIL_WORKERS * 2;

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

// Keep blocking HTTP off GPUI without starting a thread for every row scrolled past.
fn start_workers() -> async_channel::Sender<ThumbnailJob> {
    let (queue, pending) = async_channel::bounded::<ThumbnailJob>(QUEUE_CAPACITY);
    for _ in 0..THUMBNAIL_WORKERS {
        let pending = pending.clone();
        if let Err(err) = std::thread::Builder::new()
            .name("thumbnail-http".into())
            .spawn(move || {
                while let Ok(job) = pending.recv_blocking() {
                    job();
                }
            })
        {
            // If none started, dropping the last receiver closes the queue.
            eprintln!("Could not start thumbnail worker: {err}");
            break;
        }
    }
    queue
}

async fn queue_thumbnail<T: Send + 'static>(
    queue: &async_channel::Sender<ThumbnailJob>,
    fetch: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let (tx, rx) = async_channel::bounded(1);
    // Admission may wait asynchronously. A dropped future also invalidates a
    // queued job, so obsolete thumbnails don't compete for network requests.
    queue
        .send(Box::new(move || {
            if !tx.is_closed() {
                let _ = tx.try_send(fetch());
            }
        }))
        .await
        .map_err(|_| std::io::Error::other("Thumbnail workers unavailable"))?;
    rx.recv()
        .await
        .map_err(|_| std::io::Error::other("Thumbnail HTTP worker dropped"))?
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

        static QUEUE: OnceLock<async_channel::Sender<ThumbnailJob>> = OnceLock::new();
        let proxy = current_proxy_policy();
        Box::pin(queue_thumbnail(
            QUEUE.get_or_init(start_workers),
            move || fetch_thumbnail(&uri, follow, timeout, &proxy),
        ))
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
    use std::collections::HashSet;
    use std::future::Future;
    use std::sync::mpsc;
    use std::task::{Context, Waker};
    use std::time::Duration;

    use super::{
        QUEUE_CAPACITY, THUMBNAIL_WORKERS, is_allowed_http_uri, queue_thumbnail, start_workers,
    };

    #[test]
    fn limits_workers_and_skips_abandoned_requests() {
        let queue = start_workers();
        let (started, workers) = mpsc::channel();
        let (release, gate) = async_channel::bounded::<()>(1);
        let timeout = Duration::from_secs(5);

        // Hold every worker until we have seen its thread ID.
        for _ in 0..THUMBNAIL_WORKERS {
            let started = started.clone();
            let gate = gate.clone();
            assert!(
                queue
                    .try_send(Box::new(move || {
                        let _ = started.send(std::thread::current().id());
                        let _ = gate.recv_blocking();
                    }))
                    .is_ok()
            );
        }
        let ids = (0..THUMBNAIL_WORKERS)
            .map(|_| workers.recv_timeout(timeout).unwrap())
            .collect::<HashSet<_>>();
        assert_eq!(ids.len(), THUMBNAIL_WORKERS);

        let mut cx = Context::from_waker(Waker::noop());
        let (calls, observed) = mpsc::channel();
        for _ in 1..QUEUE_CAPACITY {
            let calls = calls.clone();
            let mut request = Box::pin(queue_thumbnail(&queue, move || {
                let _ = calls.send("abandoned");
                Ok(())
            }));
            assert!(request.as_mut().poll(&mut cx).is_pending());
            // Drop this request before a worker can take it.
        }
        let mut live = Box::pin(queue_thumbnail(&queue, move || {
            let _ = started.send(std::thread::current().id());
            let _ = calls.send("live");
            Ok(())
        }));
        assert!(live.as_mut().poll(&mut cx).is_pending());
        assert!(queue.is_full());
        let mut overflow = Box::pin(queue_thumbnail(&queue, || Ok(())));
        assert!(overflow.as_mut().poll(&mut cx).is_pending());
        drop(overflow);

        // Release just one worker. The live job is last in FIFO order.
        release.send_blocking(()).unwrap();
        assert!(ids.contains(&workers.recv_timeout(timeout).unwrap()));
        assert_eq!(observed.recv_timeout(timeout).unwrap(), "live");
        drop(release);
    }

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
