//! App-lifetime bridge between the serial subscription coordinator and GPUI.
use crate::app_state::AppState;
use gpui_kit::{Context, EventEmitter};
use std::thread::JoinHandle;
use std::time::Duration;
use ytdownloader_core::config::user_data_dir;
use ytdownloader_core::logs::LogLevel;
use ytdownloader_core::subscriptions::{self, Action, Client, Event, Runtime, Snapshot};

pub enum Notice {
    Saved(&'static str),
    Imported(usize, usize),
    Error(String),
}
impl EventEmitter<Notice> for AppState {}

#[derive(Default)]
pub struct Feeds {
    client: Option<Client>,
    coordinator: Option<JoinHandle<()>>,
    pub rows: Vec<Snapshot>,
    worker_active: bool,
    pub loaded: bool,
    pub error: Option<String>,
}

impl Feeds {
    pub fn busy(&self) -> bool {
        self.worker_active
    }
    pub fn send(&self, action: Action) {
        if let Some(client) = &self.client {
            client.send(action)
        }
    }
    pub fn submit(&self, action: Action) -> async_channel::Receiver<bool> {
        let (tx, rx) = async_channel::bounded(1);
        if let Some(client) = &self.client {
            client.send_with_reply(action, move |saved| {
                let _ = tx.try_send(saved);
            });
        }
        rx
    }
    pub fn stop(&mut self) -> Option<JoinHandle<()>> {
        if let Some(client) = self.client.take() {
            client.stop()
        }
        self.coordinator.take()
    }
}

pub fn start(st: &mut AppState, cx: &mut Context<AppState>) {
    let (tx, rx) = async_channel::unbounded();
    let path = user_data_dir().join("subscriptions.json");
    let (client, thread) = match subscriptions::start(path, move |event| {
        let _ = tx.try_send(event);
    }) {
        Ok(pair) => pair,
        Err(e) => {
            st.feeds.error = Some(e.to_string());
            return;
        }
    };
    st.feeds.client = Some(client.clone());
    st.feeds.coordinator = Some(thread);
    cx.spawn(async move |weak, cx| {
        while let Ok(event) = rx.recv().await {
            let Some(state) = weak.upgrade() else { break };
            if let Event::Work(work) = event {
                let client = client.clone();
                cx.spawn(async move |cx| {
                    // Read settings at dispatch time so changes apply to the next item.
                    while !work.cancelled()
                        && state.read_with(cx, |st, _| {
                            st.ytdlp_update.is_running()
                                || st.ytdlp_download_progress.is_some()
                                || st.probing_binaries
                        })
                    {
                        cx.background_executor()
                            .timer(Duration::from_millis(200))
                            .await;
                    }
                    let runtime = state.read_with(cx, |st, _| Runtime {
                        binaries: st.binaries.clone(),
                        config: st.config.clone(),
                        proxy: st.proxy_policy.clone(),
                        history: st.history.snapshot(),
                    });
                    cx.background_executor()
                        .spawn(async move { client.finish(work.run(runtime)) })
                        .detach();
                })
                .detach();
                continue;
            }
            state.update(cx, |st, cx| {
                match event {
                    Event::Changed {
                        rows,
                        worker_active,
                    } => {
                        st.feeds.worker_active = worker_active;
                        st.feeds.loaded = true;
                        st.feeds.rows = rows;
                    }
                    Event::History(item) => {
                        let id = item.id.clone();
                        let client = client.clone();
                        if let Err(e) = st
                            .history
                            .add_confirmed(*item, move || client.history_saved(id))
                        {
                            st.logs.push(LogLevel::Error, "history", e.to_string());
                        }
                    }
                    Event::Saved(key) => cx.emit(Notice::Saved(key)),
                    Event::Imported(added, skipped) => cx.emit(Notice::Imported(added, skipped)),
                    Event::Error(e) => cx.emit(Notice::Error(e)),
                    Event::LoadFailed(e) => {
                        st.logs.push(LogLevel::Error, "subscriptions", &e);
                        st.feeds.error = Some(e);
                    }
                    Event::Work(_) => {}
                }
                cx.notify();
            });
        }
    })
    .detach();
}
