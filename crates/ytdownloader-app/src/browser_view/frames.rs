//! Bounded, per-guest observations. The only accepted messages are snapshots
//! and replies to an outstanding, user-initiated playback read.
use super::BrowserView;
use crate::browser_media::{MediaCandidate, parse_snapshot};
use serde_json::Value;
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Default, Clone)]
pub(super) struct Capture(Arc<Mutex<State>>);
#[derive(Default)]
struct State {
    frames: Vec<(u32, u32, Instant, Value)>,
    received: std::collections::VecDeque<String>,
    network: Vec<(String, String)>,
    pending: std::collections::BTreeMap<(u32, u64), mpsc::Sender<String>>,
    sequence: u64,
}
impl Capture {
    #[cfg(all(test, windows))]
    pub(super) fn test_frame(&self) -> Option<u32> {
        let state = self.0.lock().ok()?;
        if !state.network.iter().any(|(u, _)| u.ends_with("/manifest")) {
            return None;
        }
        state
            .frames
            .iter()
            .find(|(_, _, _, s)| {
                s["sources"][0]
                    .as_str()
                    .is_some_and(|url| url.ends_with("/manifest"))
            })
            .map(|v| v.0)
    }
    pub(super) fn clear(&self) {
        if let Ok(mut state) = self.0.lock() {
            state.network.clear();
            state.received.clear();
            state.frames.clear();
            state.pending.clear();
        }
    }
    pub(super) fn request(&self, frame: u32, reply: mpsc::Sender<String>) -> Option<u64> {
        let mut state = self.0.lock().ok()?;
        state.sequence += 1;
        let seq = state.sequence;
        if state.pending.len() >= 32 {
            state.pending.pop_first();
        }
        state.pending.insert((frame, seq), reply);
        Some(seq)
    }
    pub(super) fn receive(&self, raw: &str) {
        if raw.len() > 400_000 {
            return;
        }
        let Ok(mut data) = serde_json::from_str::<Value>(raw) else {
            return;
        };
        let Some(frame) = number(&data["frame"]) else {
            return;
        };
        let Ok(mut state) = self.0.lock() else { return };
        if let Some(seq) = data["seq"].as_u64() {
            if let Some(reply) = state.pending.remove(&(frame, seq)) {
                let _ = reply.send(data["result"].to_string());
            }
        } else if raw.len() <= 128 * 1024
            && let Some(token) = number(&data["token"])
            && data["snapshot"].is_object()
        {
            state
                .frames
                .retain(|(f, _, time, _)| *f != frame && time.elapsed() < Duration::from_secs(3));
            if state.frames.len() < 24 {
                state
                    .frames
                    .push((frame, token, Instant::now(), data["snapshot"].take()));
            }
        }
    }
    pub(super) fn received(&self, target: &str) -> bool {
        self.0
            .lock()
            .is_ok_and(|s| s.received.iter().rev().any(|u| u == target))
    }
    #[cfg(windows)]
    fn response(&self, url: String, mime: String, range: String) {
        if url.len() > 4096 || mime.len() > 128 {
            return;
        }
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if (mime.starts_with("video/")
            || mime.starts_with("audio/")
            || mime == "application/octet-stream"
            || path.ends_with(".ts")
            || path.ends_with(".m4s"))
            && let Ok(mut state) = self.0.lock()
        {
            if state.received.len() >= 12000 {
                state.received.pop_front();
            }
            state.received.push_back(if range.is_empty() {
                url.clone()
            } else {
                format!("{url} {range}")
            });
        }
        if path.ends_with(".ts")
            || path.ends_with(".m4s")
            || path.contains("/segment-")
            || path.contains("/init.")
        {
            return;
        }
        if ![".m3u8", ".mpd", ".mp4", ".webm", ".mov", ".mkv"]
            .iter()
            .any(|e| path.ends_with(e))
            && !mime.contains("mpegurl")
            && !mime.contains("dash+xml")
            && !mime.starts_with("video/")
        {
            return;
        }
        if let Ok(mut state) = self.0.lock() {
            if state.network.iter().any(|(u, _)| u == &url) {
                return;
            }
            if state.network.len() >= 64 {
                state.network.remove(0);
            }
            state.network.push((url, mime));
        }
    }
}
fn number(v: &Value) -> Option<u32> {
    u32::try_from(v.as_u64()?).ok().filter(|n| *n != 0)
}
impl BrowserView {
    pub(super) fn candidates(&self, url: &str, raw: &str) -> Vec<MediaCandidate> {
        let mut rows = parse_snapshot(url, raw);
        if raw.len() > 128 * 1024 {
            return rows;
        }
        let Ok(mut top) = serde_json::from_str::<Value>(raw) else {
            return rows;
        };
        let Some(token) = number(&top["token"]) else {
            return rows;
        };
        if top["page"] != url {
            return rows;
        }
        let Ok(parent) = url::Url::parse(url) else {
            return rows;
        };
        let Ok(state) = self.capture.0.lock() else {
            return rows;
        };
        for (frame, key, time, snapshot) in &state.frames {
            if *key != token || time.elapsed() > Duration::from_secs(3) {
                continue;
            }
            let Some(page) = snapshot["page"].as_str() else {
                continue;
            };
            let Ok(mut origin) = url::Url::parse(page) else {
                continue;
            };
            origin.set_fragment(None);
            if !crate::browser_media::allowed(&parent, &origin) {
                continue;
            }
            let mut child = snapshot.clone();
            child["title"] = top["title"].clone();
            for mut row in parse_snapshot(page, &child.to_string()) {
                if rows.len() >= 32 {
                    break;
                }
                row.frame = *frame;
                if let Some((_, id)) = row.player {
                    row.player = Some((*frame, id));
                } else if rows.iter().any(|r| r.url == row.url) {
                    continue;
                }
                rows.push(row);
            }
        }
        // Network-only hits include worker requests which page scripts never see.
        let mut network: Vec<_> = state.network.iter().collect();
        network.sort_by_key(|(url, mime)| {
            !(mime.contains("mpegurl")
                || mime.contains("dash+xml")
                || url.contains(".m3u8")
                || url.contains(".mpd"))
        });
        top["sources"] = Value::Array(
            network
                .iter()
                .take(24)
                .map(|(u, _)| Value::String(u.clone()))
                .collect(),
        );
        top["types"] = Value::Array(
            network
                .iter()
                .take(24)
                .map(|(_, m)| Value::String(m.clone()))
                .collect(),
        );
        top["players"] = Value::Null;
        top["details"] = Value::Null;
        for row in parse_snapshot(url, &top.to_string()) {
            if rows.len() < 32 && !rows.iter().any(|r| r.url == row.url) {
                rows.push(row);
            }
        }
        // Worker responses have no reliable frame attribution. Only a URL
        // also present in the selected track can establish a segment host.
        if !state.received.is_empty() {
            let observed = Arc::new(
                state
                    .received
                    .iter()
                    .rev()
                    .take(512)
                    .filter_map(|entry| crate::browser_media::http_url(entry.split(' ').next()?))
                    .filter(|target| crate::browser_media::allowed(&parent, target))
                    .collect(),
            );
            for row in &mut rows {
                if matches!(row.kind.as_str(), "HLS" | "DASH")
                    && let Some(media) = Arc::get_mut(&mut row.media)
                {
                    media.set_observed_segments(Arc::clone(&observed));
                }
            }
        }
        rows
    }
}

#[cfg(windows)]
mod windows_capture {
    use super::*;
    use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
    use windows::core::{Interface, PWSTR, w};
    use wry::WebViewExtWindows as _;

    // SAFETY: all COM calls and callbacks run on the owning webview apartment.
    fn attach(frame: ICoreWebView2Frame, capture: Capture) -> windows::core::Result<()> {
        unsafe {
            if let Ok(parent) = frame.cast::<ICoreWebView2Frame7>() {
                let nested = capture.clone();
                let _ = parent.add_FrameCreated(
                    &FrameChildFrameCreatedEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let _ = attach(args.Frame()?, nested.clone());
                        }
                        Ok(())
                    })),
                    &mut 0,
                );
            }
            frame.cast::<ICoreWebView2Frame2>()?.add_WebMessageReceived(
                &FrameWebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                    let mut value = PWSTR::null();
                    if let Some(args) = args
                        && args.TryGetWebMessageAsString(&mut value).is_ok()
                    {
                        capture.receive(&take_pwstr(value));
                    }
                    Ok(())
                })),
                &mut 0,
            )
        }
    }

    impl Capture {
        pub(in super::super) fn install(&self, guest: &wry::WebView) -> windows::core::Result<()> {
            let view = guest.webview().cast::<ICoreWebView2_4>()?;
            let frames = self.clone();
            let network = self.clone();
            unsafe {
                view.add_FrameCreated(
                    &FrameCreatedEventHandler::create(Box::new(move |_, args| {
                        if let Some(args) = args {
                            let _ = attach(args.Frame()?, frames.clone());
                        }
                        Ok(())
                    })),
                    &mut 0,
                )?;
                view.add_WebResourceResponseReceived(
                    &WebResourceResponseReceivedEventHandler::create(Box::new(move |_, args| {
                        let Some(args) = args else { return Ok(()) };
                        let response = args.Response()?;
                        let mut status = 0;
                        response.StatusCode(&mut status)?;
                        if status != 200 && status != 206 {
                            return Ok(());
                        }
                        let mut value = PWSTR::null();
                        args.Request()?.Uri(&mut value)?;
                        let url = take_pwstr(value);
                        let mut content = PWSTR::null();
                        let mime = if response
                            .Headers()?
                            .GetHeader(w!("Content-Type"), &mut content)
                            .is_ok()
                        {
                            take_pwstr(content)
                                .split(';')
                                .next()
                                .unwrap_or("")
                                .trim()
                                .to_ascii_lowercase()
                        } else {
                            String::new()
                        };
                        let mut header = PWSTR::null();
                        let range = if status == 206
                            && args
                                .Request()?
                                .Headers()?
                                .GetHeader(w!("Range"), &mut header)
                                .is_ok()
                        {
                            take_pwstr(header)
                        } else {
                            String::new()
                        };
                        network.response(url, mime, range);
                        Ok(())
                    })),
                    &mut 0,
                )
            }
        }
    }
}
