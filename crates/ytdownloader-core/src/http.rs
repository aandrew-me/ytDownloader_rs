//! Pooled HTTP transport for app-owned downloads. Call from a blocking worker.

use std::io::{self, Read};
use std::sync::Mutex;
use std::time::Duration;

use reqwest::blocking::{Client, ClientBuilder, RequestBuilder};
use reqwest::redirect::Policy;
use reqwest::{NoProxy, Proxy};

use crate::config::ProxyPolicy;

pub(crate) const GITHUB_USER_AGENT: &str = "ytDownloader-rs";

#[derive(Clone, Copy)]
pub enum Redirects {
    None,
    HttpAndHttps,
    HttpsOnly,
}

type CachedClient = Mutex<Option<(ProxyPolicy, Client)>>;

pub fn get(
    url: &str,
    proxy: &ProxyPolicy,
    redirects: Redirects,
    timeout: Duration,
) -> Result<RequestBuilder, reqwest::Error> {
    Ok(pooled_get(url, proxy, redirects)?.timeout(timeout))
}

// The blocking client applies its timeout to each Read. A request-level
// timeout also sets an overall deadline on the underlying async request.
pub(crate) fn pooled_get(
    url: &str,
    proxy: &ProxyPolicy,
    redirects: Redirects,
) -> Result<RequestBuilder, reqwest::Error> {
    static NO_REDIRECTS: CachedClient = Mutex::new(None);
    static HTTP: CachedClient = Mutex::new(None);
    static HTTPS: CachedClient = Mutex::new(None);

    let cache = match redirects {
        Redirects::None => &NO_REDIRECTS,
        Redirects::HttpAndHttps => &HTTP,
        Redirects::HttpsOnly => &HTTPS,
    };
    let mut cached = cache.lock().unwrap_or_else(|error| error.into_inner());
    if let Some((policy, client)) = cached.as_ref()
        && policy == proxy
    {
        return Ok(client.get(url));
    }

    let https_only = matches!(redirects, Redirects::HttpsOnly);
    let builder = Client::builder()
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(30))
        .use_rustls_tls()
        .https_only(https_only)
        .redirect(match redirects {
            Redirects::None => Policy::none(),
            _ => Policy::limited(50),
        })
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd();
    let client = configure_proxy(builder, proxy, https_only, NoProxy::from_env())?.build()?;
    let request = client.get(url);
    *cached = Some((proxy.clone(), client));
    Ok(request)
}

fn configure_proxy(
    mut builder: ClientBuilder,
    proxy: &ProxyPolicy,
    https_only: bool,
    no_proxy: Option<NoProxy>,
) -> Result<ClientBuilder, reqwest::Error> {
    if let Some(url) = proxy.url() {
        let remote_dns = url
            .strip_prefix("socks5://")
            .map(|address| format!("socks5h://{address}"));
        let mut configured = Proxy::all(remote_dns.as_deref().unwrap_or(url))
            .map_err(reqwest::Error::without_url)?;
        // Thumbnails honor NO_PROXY. HTTPS downloads always use an explicitly selected proxy.
        if !https_only {
            configured = configured.no_proxy(no_proxy);
        }
        builder = builder.proxy(configured);
    } else if matches!(proxy, ProxyPolicy::Direct)
        || (https_only && matches!(proxy, ProxyPolicy::Unconfigured))
    {
        builder = builder.no_proxy();
    }
    Ok(builder)
}

pub fn read_limited(reader: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "HTTP response exceeded its size limit",
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    use super::*;

    fn serve_once(reply: &'static [u8]) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            for line in BufReader::new(&stream).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            stream.write_all(reply).unwrap();
        });
        (url, server)
    }

    #[test]
    fn bounds_chunked_body_without_content_length() {
        let (url, server) = serve_once(
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\ndata\r\n0\r\n\r\n",
        );
        let response = get(
            &url,
            &ProxyPolicy::Direct,
            Redirects::HttpAndHttps,
            Duration::from_secs(5),
        )
        .unwrap()
        .send()
        .unwrap();
        assert_eq!(response.content_length(), None);
        assert_eq!(
            read_limited(response, 3).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        server.join().unwrap();
        assert_eq!(read_limited(&b"data"[..], 4).unwrap(), b"data");
    }

    #[test]
    fn respects_direct_and_explicit_proxy_bypass_rules() {
        for (direct, https_only, use_proxy) in [
            (true, true, false),
            (false, false, false),
            (false, true, true),
        ] {
            let (server_url, server) = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            let (url, proxy_url) = if use_proxy {
                ("http://127.0.0.1:0/", server_url.as_str())
            } else {
                (server_url.as_str(), "http://127.0.0.1:0/")
            };
            let policy = if direct {
                ProxyPolicy::Direct
            } else {
                ProxyPolicy::Custom(proxy_url.to_owned())
            };
            // A configured proxy would fail the direct case unless the policy clears it.
            let mut builder = Client::builder();
            if direct {
                builder = builder.proxy(Proxy::all(proxy_url).unwrap());
            }
            let client = configure_proxy(
                builder,
                &policy,
                https_only,
                NoProxy::from_string("127.0.0.1"),
            )
            .unwrap()
            .build()
            .unwrap();
            let response = client
                .get(url)
                .timeout(Duration::from_secs(5))
                .send()
                .unwrap();
            assert!(response.status().is_success());
            server.join().unwrap();
        }
    }

    #[test]
    fn explicit_socks5_proxy_resolves_names_remotely() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = ProxyPolicy::Custom(format!("socks5://{}", listener.local_addr().unwrap()));
        let (sent, received) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut greeting = [0; 3];
            stream.read_exact(&mut greeting).unwrap();
            assert_eq!(greeting, [5, 1, 0]);
            stream.write_all(&[5, 0]).unwrap();

            let mut connect = [0; 5];
            stream.read_exact(&mut connect).unwrap();
            assert_eq!(&connect[..4], &[5, 1, 0, 3]); // Connect using a hostname.
            let mut host = vec![0; usize::from(connect[4])];
            stream.read_exact(&mut host).unwrap();
            sent.send(host).unwrap();
        });
        let result = get(
            "https://update.invalid/",
            &proxy,
            Redirects::HttpsOnly,
            Duration::from_secs(5),
        )
        .unwrap()
        .send();
        assert!(result.is_err()); // The fixture closes before opening a tunnel.
        assert_eq!(
            received.recv_timeout(Duration::from_secs(1)).unwrap(),
            b"update.invalid"
        );
    }
}
