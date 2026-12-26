//! Durable subscriptions. A single coordinator serializes writes and dispatches
//! one blocking task at a time, so edits can still interrupt a running worker.
mod source;
mod storage;
mod worker;

use crate::history::{HistoryItem, current_epoch_millis};
use crate::subprocess::CancelHandle;
use serde::{Deserialize, Serialize};
pub use source::normalize_source;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;
use storage::{Record, Store};
pub use worker::{
    AUDIO_FORMATS, BITRATES, CODECS, Completion, FRAME_RATES, RESOLUTIONS, Runtime, VIDEO_FORMATS,
    Work,
};
use worker::{Outcome, Task};

pub const INTERVALS: &[u32] = &[0, 30, 60, 120, 360, 720, 1440, 10080];

#[derive(Default, Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    #[serde(rename = "type")]
    pub media_type: String,
    pub format: String,
    pub quality: String,
    pub codec: String,
    pub frame_rate: String,
    pub audio_language: String,
    pub subtitles: String,
}

#[derive(Clone, Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub directory: String,
    pub name: String,
    pub interval_minutes: u32,
    pub download_options: Options,
}

#[derive(Clone, Serialize, Debug)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub url: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    unverified: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    selected: bool,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Scanning,
    Downloading,
    Error(String),
}

impl Status {
    pub fn busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Scanning | Self::Downloading)
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub id: String,
    pub url: String,
    pub title: String,
    pub settings: Settings,
    pub enabled: bool,
    pub first_check_includes_older: Option<bool>,
    pub last_checked_at: Option<u64>,
    pub pending_count: usize,
    pub status: Status,
    pub missing: Option<Arc<Vec<Entry>>>,
}

pub enum Action {
    Add(String, Settings, bool),
    Configure(String, Settings),
    Directory(String, String),
    Enable(String, bool),
    Remove(String),
    Check(String),
    Scan(String),
    Backfill(String, HashSet<String>),
    CloseScan(String),
    Export(PathBuf),
    Import(PathBuf),
}

pub enum Event {
    Changed {
        rows: Vec<Snapshot>,
        worker_active: bool,
    },
    Work(Box<Work>),
    History(Box<HistoryItem>),
    Saved(&'static str),
    Imported(usize, usize),
    Error(String),
    LoadFailed(String),
}

enum Message {
    Action(Box<Action>, Option<Box<dyn FnOnce(bool) + Send>>),
    Finish(Box<Completion>),
    HistorySaved(String),
    Stop,
}

#[derive(Clone)]
pub struct Client(mpsc::Sender<Message>);
impl Client {
    pub fn send(&self, action: Action) {
        let _ = self.0.send(Message::Action(Box::new(action), None));
    }
    pub fn send_with_reply(&self, action: Action, reply: impl FnOnce(bool) + Send + 'static) {
        let _ = self
            .0
            .send(Message::Action(Box::new(action), Some(Box::new(reply))));
    }
    pub fn finish(&self, result: Completion) {
        let _ = self.0.send(Message::Finish(Box::new(result)));
    }
    pub fn history_saved(&self, id: String) {
        let _ = self.0.send(Message::HistorySaved(id));
    }
    pub fn stop(&self) {
        let _ = self.0.send(Message::Stop);
    }
}

pub fn start(
    path: PathBuf,
    notify: impl Fn(Event) + Send + 'static,
) -> std::io::Result<(Client, thread::JoinHandle<()>)> {
    let (tx, rx) = mpsc::channel();
    let thread = thread::Builder::new()
        .name("subscriptions".into())
        .spawn(move || {
            let store = match Store::load(path) {
                Ok(store) => store,
                Err(e) => {
                    notify(Event::LoadFailed(e));
                    return;
                }
            };
            let mut manager = Manager::new(store, Box::new(notify));
            manager.advance();
            loop {
                match rx.recv_timeout(Duration::from_secs(60)) {
                    Ok(Message::Action(action, reply)) => {
                        let result = manager.action(*action);
                        if let Some(reply) = reply {
                            reply(result.is_ok());
                        }
                        if let Err(e) = result {
                            (manager.notify)(Event::Error(e))
                        }
                    }
                    Ok(Message::Finish(result)) => manager.finish(*result),
                    Ok(Message::HistorySaved(id)) => {
                        manager.store.pending_history.retain(|item| item.id != id);
                        if let Err(e) = manager.store.save() {
                            (manager.notify)(Event::Error(e));
                        }
                        continue;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if manager.active.is_some()
                            || manager.next_due(current_epoch_millis()).is_none()
                        {
                            continue;
                        }
                    }
                    _ => {
                        if let Some(active) = manager.active.take() {
                            active.cancel.cancel()
                        }
                        break;
                    }
                }
                manager.advance();
            }
        })?;
    Ok((Client(tx), thread))
}

#[derive(Default)]
struct Activity {
    status: Status,
    attempted: Option<u64>,
    failed: Option<u64>,
    force: bool,
    missing: Option<Arc<Vec<Entry>>>,
}

enum Job {
    Check,
    Scan,
    Retry,
    Backfill(Vec<Entry>),
    Download {
        entry_id: String,
        remaining: VecDeque<String>,
        failure: Option<String>,
    },
}

struct Active {
    id: String,
    job: Job,
    cancel: CancelHandle,
    discarded: bool,
}

struct Manager {
    store: Store,
    activity: HashMap<String, Activity>,
    queue: VecDeque<(String, Job)>,
    active: Option<Active>,
    notify: Box<dyn Fn(Event) + Send>,
}

impl Manager {
    fn new(store: Store, notify: Box<dyn Fn(Event) + Send>) -> Self {
        for item in &store.pending_history {
            notify(Event::History(Box::new(item.clone())));
        }
        Self {
            store,
            notify,
            activity: HashMap::new(),
            queue: VecDeque::new(),
            active: None,
        }
    }

    fn index(&self, id: &str) -> Result<usize, String> {
        self.store
            .records
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| "Subscription not found".into())
    }

    fn interrupt(&mut self, id: &str) {
        self.queue.retain(|(key, _)| key != id);
        if let Some(active) = &mut self.active
            && active.id == id
        {
            active.discarded = true;
            active.cancel.cancel();
        }
        let state = self.activity.entry(id.to_owned()).or_default();
        state.status = Status::Idle;
        state.missing = None;
    }

    fn action(&mut self, action: Action) -> Result<(), String> {
        match action {
            Action::Add(url, settings, include) => {
                let row = Record::new(&url, settings, include)?;
                self.store.append(vec![row])?;
                (self.notify)(Event::Saved("subscriptionAdded"));
            }
            Action::Configure(id, settings) => self.configure(id, settings)?,
            Action::Directory(id, path) => {
                let mut settings = self.store.records[self.index(&id)?].settings.clone();
                settings.directory = path;
                self.configure(id, settings)?;
            }
            Action::Enable(id, enabled) => {
                let index = self.index(&id)?;
                let mut row = self.store.records[index].clone();
                if row.enabled == enabled {
                    return Ok(());
                }
                row.enabled = enabled;
                for entry in &mut row.pending {
                    entry.selected = false;
                }
                self.store.replace(index, row)?;
                self.interrupt(&id);
                let state = self.activity.entry(id).or_default();
                state.force = enabled;
                state.failed = None;
            }
            Action::Remove(id) => {
                self.store.remove(self.index(&id)?)?;
                self.interrupt(&id);
                self.activity.remove(&id);
            }
            Action::Export(path) => {
                self.store.export(&path)?;
                (self.notify)(Event::Saved("subscriptionsBackupExported"));
            }
            Action::Import(path) => {
                let (added, skipped) = self.store.import(&path)?;
                (self.notify)(Event::Imported(added, skipped));
            }
            Action::CloseScan(id) => self.activity.entry(id).or_default().missing = None,
            Action::Check(id) => self.enqueue(id, Job::Check)?,
            Action::Scan(id) => self.enqueue(id, Job::Scan)?,
            Action::Backfill(id, ids) => {
                let entries = self
                    .activity
                    .get(&id)
                    .and_then(|s| s.missing.as_ref())
                    .ok_or("scanFailed")?;
                let selected: Vec<_> = entries
                    .iter()
                    .filter(|e| ids.contains(&e.id))
                    .cloned()
                    .collect();
                if selected.len() != ids.len() || selected.is_empty() {
                    return Err("queueVideosFailed".into());
                }
                self.enqueue(id, Job::Backfill(selected))?;
            }
        }
        Ok(())
    }

    fn configure(&mut self, id: String, mut settings: Settings) -> Result<(), String> {
        settings.validate()?;
        let index = self.index(&id)?;
        let mut row = self.store.records[index].clone();
        let changed = row.settings.directory != settings.directory;
        row.create_directory |= changed;
        row.settings = settings;
        self.store.replace(index, row)?;
        if changed {
            self.interrupt(&id);
            let state = self.activity.entry(id).or_default();
            state.force = true;
            state.failed = None;
        }
        (self.notify)(Event::Saved("subscriptionSettingsSaved"));
        Ok(())
    }

    fn enqueue(&mut self, id: String, job: Job) -> Result<(), String> {
        self.index(&id)?;
        let state = self.activity.entry(id.clone()).or_default();
        if state.status.busy() {
            return Ok(());
        }
        state.status = if matches!(job, Job::Scan) {
            state.missing = None;
            Status::Scanning
        } else {
            Status::Checking
        };
        self.queue.push_back((id, job));
        Ok(())
    }

    fn next_due(&self, now: u64) -> Option<(String, Job)> {
        for row in &self.store.records {
            let activity = self.activity.get(&row.id);
            if !row.enabled {
                if row.pending.iter().any(|e| e.selected && !e.unverified)
                    && activity
                        .and_then(|s| s.failed)
                        .is_none_or(|ts| now.saturating_sub(ts) >= 60_000)
                {
                    return Some((row.id.clone(), Job::Retry));
                }
                continue;
            }
            let last = row.last_checked_at.max(activity.and_then(|s| s.attempted));
            let interval = u64::from(row.settings.interval_minutes) * 60_000;
            if interval == 0 {
                if last.is_none() && !row.baseline_done {
                    return Some((row.id.clone(), Job::Check));
                }
                continue;
            }
            let due = |ts: u64| now.saturating_sub(ts) >= interval;
            if activity.is_some_and(|s| s.force) || last.is_none_or(due) {
                return Some((row.id.clone(), Job::Check));
            }
            if row.pending.iter().any(|e| !e.unverified)
                && activity.and_then(|s| s.failed).is_none_or(due)
            {
                return Some((row.id.clone(), Job::Retry));
            }
        }
        None
    }

    fn advance(&mut self) {
        let mut work = None;
        while self.active.is_none() {
            let Some((id, job)) = self
                .queue
                .pop_front()
                .or_else(|| self.next_due(current_epoch_millis()))
            else {
                break;
            };
            let Ok(index) = self.index(&id) else { continue };
            let row = &self.store.records[index];
            let state = self.activity.entry(id.clone()).or_default();
            let task = match &job {
                Job::Download { entry_id, .. } => {
                    let Some(entry) = row.pending.iter().find(|e| {
                        &e.id == entry_id && !e.unverified && (row.enabled || e.selected)
                    }) else {
                        continue;
                    };
                    state.status = Status::Downloading;
                    Task::Download(entry.clone())
                }
                Job::Scan => {
                    state.status = Status::Scanning;
                    Task::Inspect {
                        source: Some(row.url.clone()),
                        pending: Vec::new(),
                    }
                }
                Job::Check | Job::Retry | Job::Backfill(_) => {
                    let check = matches!(job, Job::Check);
                    if check {
                        state.force = false;
                    }
                    state.status = Status::Checking;
                    let mut pending: Vec<_> = row
                        .pending
                        .iter()
                        .filter(|e| !e.unverified)
                        .cloned()
                        .collect();
                    if let Job::Backfill(entries) = &job {
                        pending.extend_from_slice(entries)
                    }
                    Task::Inspect {
                        source: check.then(|| row.url.clone()),
                        pending,
                    }
                }
            };
            let cancel = CancelHandle::new();
            work = Some(Work {
                task,
                settings: row.settings.clone(),
                create_directory: row.create_directory,
                cancel: cancel.clone(),
            });
            self.active = Some(Active {
                id,
                job,
                cancel,
                discarded: false,
            });
        }
        let snapshots = self
            .store
            .records
            .iter()
            .map(|r| {
                let state = self.activity.entry(r.id.clone()).or_default();
                Snapshot {
                    id: r.id.clone(),
                    url: r.url.clone(),
                    title: r.title.clone(),
                    settings: r.settings.clone(),
                    enabled: r.enabled,
                    first_check_includes_older: (!r.baseline_done).then_some(r.include_existing),
                    last_checked_at: r.last_checked_at,
                    pending_count: r.pending.len(),
                    status: state.status.clone(),
                    missing: state.missing.clone(),
                }
            })
            .collect();
        (self.notify)(Event::Changed {
            rows: snapshots,
            worker_active: self.active.is_some(),
        });
        if let Some(work) = work {
            (self.notify)(Event::Work(Box::new(work)))
        }
    }

    fn finish(&mut self, completion: Completion) {
        let Some(Active {
            id, job, discarded, ..
        }) = self.active.take()
        else {
            return;
        };
        if discarded {
            return;
        }
        let Ok(index) = self.index(&id) else { return };
        let now = current_epoch_millis();
        let state = self.activity.entry(id.clone()).or_default();
        if matches!(job, Job::Check) {
            state.attempted = Some(now)
        }
        let scan = matches!(job, Job::Scan);
        let result = match job {
            Job::Download {
                entry_id,
                remaining,
                failure,
            } => {
                let failure = match completion.0 {
                    Ok(Outcome::Downloaded(mut item)) => {
                        item.id = uuid::Uuid::new_v4().to_string();
                        item.timestamp = now;
                        let pending = &mut self.store.records[index].pending;
                        if let Some(pos) = pending.iter().position(|e| e.id == entry_id) {
                            let entry = pending.remove(pos);
                            // Retire the download and persist the history obligation atomically.
                            self.store.pending_history.push(item.clone());
                            if let Err(e) = self.store.save() {
                                self.store.pending_history.pop();
                                self.store.records[index].pending.insert(pos, entry);
                                state.failed = Some(now);
                                state.status = Status::Error(e);
                                return;
                            }
                            (self.notify)(Event::History(Box::new(item)));
                        }
                        failure
                    }
                    Err(e) => Some(e),
                    _ => Some("checkFailed".into()),
                };
                Self::continue_downloads(&mut self.queue, id.clone(), remaining, failure)
            }
            _ => completion
                .0
                .and_then(|outcome| self.reconcile(index, job, outcome, now)),
        };
        let state = self.activity.entry(id).or_default();
        state.status = match result {
            Ok(()) => {
                if self.store.records[index].pending.is_empty() {
                    state.failed = None
                }
                Status::Idle
            }
            Err(e) => {
                if !scan {
                    state.failed = Some(now)
                }
                Status::Error(e)
            }
        };
    }

    fn continue_downloads(
        queue: &mut VecDeque<(String, Job)>,
        id: String,
        mut remaining: VecDeque<String>,
        failure: Option<String>,
    ) -> Result<(), String> {
        if let Some(entry_id) = remaining.pop_front() {
            queue.push_front((
                id,
                Job::Download {
                    entry_id,
                    remaining,
                    failure,
                },
            ));
        } else if let Some(e) = failure {
            return Err(e);
        }
        Ok(())
    }

    fn reconcile(
        &mut self,
        index: usize,
        job: Job,
        outcome: Outcome,
        now: u64,
    ) -> Result<(), String> {
        let Outcome::Inspected { listing, existing } = outcome else {
            return Err("checkFailed".into());
        };
        let mut row = self.store.records[index].clone();
        let id = row.id.clone();
        let state = self.activity.entry(id.clone()).or_default();
        let initialized = row.create_directory && existing.is_ok();
        if initialized {
            row.create_directory = false;
        }

        let backfill = matches!(job, Job::Backfill(_));
        if let Some(listing) = listing {
            if matches!(job, Job::Scan) {
                let existing = existing?;
                if initialized {
                    self.store.replace(index, row)?;
                }
                state.missing = Some(Arc::new(
                    listing
                        .entries
                        .into_iter()
                        .filter(|e| !existing.contains(&e.id))
                        .collect(),
                ));
                return Ok(());
            }
            // Never dispatch backup URLs. Even if the folder is offline, persist
            // verification against the current source before a later retry.
            if row.pending.iter().any(|e| e.unverified) {
                let by_id: HashMap<_, _> = listing.entries.iter().map(|e| (&e.id, e)).collect();
                row.pending.retain_mut(|e| {
                    if !e.unverified {
                        return true;
                    }
                    if let Some(&verified) = by_id.get(&e.id) {
                        *e = verified.clone();
                        true
                    } else if !listing.complete {
                        true
                    } else {
                        row.known_ids.remove(&e.id);
                        false
                    }
                });
            }
            if row.baseline_done || existing.is_ok() {
                if !listing.title.is_empty() {
                    row.title = listing.title
                }
                if let Ok(ids) = &existing {
                    row.known_ids.extend(ids.iter().cloned())
                }
                for entry in listing.entries {
                    if row.known_ids.insert(entry.id.clone())
                        && (row.baseline_done || row.include_existing)
                    {
                        row.pending.push(entry);
                    }
                }
                if existing.is_ok() {
                    row.baseline_done = true;
                    row.last_checked_at = Some(now)
                }
            }
        } else if let Job::Backfill(mut entries) = job {
            let ids: HashSet<_> = entries.iter().map(|e| e.id.clone()).collect();
            // A failed re-scan must not revoke a previously accepted selection.
            if existing.is_err() {
                let pending: HashSet<_> = row.pending.iter().map(|e| &e.id).collect();
                entries.retain(|e| !pending.contains(&e.id));
            } else {
                for entry in &mut entries {
                    entry.selected = !row.enabled;
                }
                row.pending.retain(|e| !ids.contains(&e.id));
            }
            row.known_ids.extend(ids.iter().cloned());
            row.pending.extend(entries);
        }
        if let Ok(ids) = &existing {
            row.pending
                .retain(|e| e.unverified || (!row.enabled && !e.selected) || !ids.contains(&e.id));
        }
        let remaining = row
            .pending
            .iter()
            .filter(|e| !e.unverified && (row.enabled || e.selected))
            .map(|e| e.id.clone())
            .collect();
        self.store.replace(index, row)?;
        existing?;
        if backfill {
            state.missing = None;
            (self.notify)(Event::Saved("scanVideosQueued"));
        }
        Self::continue_downloads(&mut self.queue, id, remaining, None)
    }
}

#[cfg(test)]
mod tests;
