use super::{Entry, INTERVALS, Settings, source};
use crate::history::{HistoryItem, current_epoch_millis};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use uuid::Uuid;

const BACKUP_LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    pub id: String,
    pub url: String,
    #[serde(flatten)]
    pub settings: Settings,
    pub include_existing: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub create_directory: bool,
    pub title: String,
    pub enabled: bool,
    pub last_checked_at: Option<u64>,
    pub baseline_done: bool,
    pub known_ids: BTreeSet<String>,
    pub pending: Vec<Entry>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Definition {
    id: Value,
    url: String,
    directory: String,
    name: Option<String>,
    interval_minutes: Option<u32>,
    download_options: Value,
    include_existing: Value,
    create_directory: Value,
    title: Value,
    enabled: Value,
    last_checked_at: Value,
    baseline_done: Value,
    pending: Option<Vec<Value>>,
    known_ids: Option<Vec<Value>>,
}

impl Settings {
    pub(super) fn validate(&mut self) -> Result<(), String> {
        let dir = self.directory.trim();
        if dir.is_empty() || !Path::new(dir).is_absolute() || dir.contains('\0') {
            return Err("directoryRequired".into());
        }
        self.directory = std::path::absolute(dir)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned();
        if !INTERVALS.contains(&self.interval_minutes) {
            return Err("subscriptionInterval".into());
        }
        self.name = self.name.trim().into();
        self.download_options.normalize();
        Ok(())
    }
}

impl Record {
    pub fn new(url: &str, mut settings: Settings, include_existing: bool) -> Result<Self, String> {
        let url = source::normalize_source(url)?;
        settings.validate()?;
        Ok(Self {
            id: Uuid::new_v4().to_string(),
            url,
            settings,
            include_existing,
            create_directory: true,
            title: String::new(),
            enabled: true,
            last_checked_at: None,
            baseline_done: false,
            known_ids: BTreeSet::new(),
            pending: Vec::new(),
        })
    }

    fn from_json(raw: Value, import: bool) -> Result<Self, String> {
        if !raw.is_object() {
            return Err("subscriptionsBackupInvalidJson".into());
        }
        let data: Definition = serde_json::from_value(raw).map_err(|e| e.to_string())?;
        let interval = data
            .interval_minutes
            .filter(|n| import || INTERVALS.contains(n))
            .unwrap_or(60);
        let settings = Settings {
            name: data.name.unwrap_or_default(),
            directory: data.directory,
            interval_minutes: interval,
            download_options: serde_json::from_value(data.download_options).unwrap_or_default(),
        };
        let mut record = Self::new(&data.url, settings, data.include_existing == true)?;
        record.title = data.title.as_str().unwrap_or_default().into();
        record.enabled = !import && data.enabled != false;
        // Legacy records and backups may point to temporarily offline destinations.
        record.create_directory = !import && data.create_directory == true;
        if !import {
            if let Some(id) = data.id.as_str().filter(|s| !s.is_empty()) {
                record.id = id.into()
            }
            record.last_checked_at = data.last_checked_at.as_u64();
            record.baseline_done = record.last_checked_at.is_some() || data.baseline_done == true;
            for id in data.known_ids.into_iter().flatten() {
                if let Some(s) = id.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    record.known_ids.insert(s.into());
                }
            }
        }
        let mut seen = HashSet::new();
        for row in data.pending.into_iter().flatten() {
            let Some(id) = row["id"].as_str().map(str::trim) else {
                continue;
            };
            let mut entry = Entry {
                id: id.into(),
                url: row["url"].as_str().unwrap_or_default().into(),
                title: row["title"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(id)
                    .into(),
                unverified: import || row["unverified"] == true,
                selected: !import && row["selected"] == true,
            };
            let Some(url) = source::backup_url(&record.url, &entry) else {
                continue;
            };
            if !seen.insert(entry.id.clone()) {
                continue;
            }
            entry.url = url;
            record.known_ids.insert(entry.id.clone());
            record.pending.push(entry);
        }
        Ok(record)
    }

    fn key(&self) -> (String, String) {
        let dir = &self.settings.directory;
        (
            self.url.clone(),
            if cfg!(windows) {
                dir.to_lowercase()
            } else {
                dir.clone()
            },
        )
    }
}

#[derive(Serialize)]
struct State<'a> {
    version: u8,
    subscriptions: &'a [Record],
    #[serde(
        rename = "pendingHistory",
        skip_serializing_if = "<[HistoryItem]>::is_empty"
    )]
    pending_history: &'a [HistoryItem],
}

fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Missing parent folder"))?;
    let mut tmp = NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

pub(super) struct Store {
    pub path: PathBuf,
    pub records: Vec<Record>,
    pub pending_history: Vec<HistoryItem>,
}

impl Store {
    pub fn load(path: PathBuf) -> Result<Self, String> {
        let mut result = Self {
            path,
            records: Vec::new(),
            pending_history: Vec::new(),
        };
        let bytes = match fs::read(&result.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(result),
            Err(e) => return Err(e.to_string()),
        };
        let mut value = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        if let Some(items) = value.get_mut("pendingHistory") {
            result.pending_history =
                serde_json::from_value(items.take()).map_err(|e| e.to_string())?;
        }
        let rows = if value.is_array() {
            value.as_array_mut()
        } else {
            value.get_mut("subscriptions").and_then(Value::as_array_mut)
        };
        let Some(rows) = rows else {
            if !result.path.symlink_metadata().is_ok_and(|m| m.is_file()) {
                return Err("subscriptionsLoadError".into());
            }
            let target = result.path.with_extension(format!(
                "json.{}.{}.corrupt",
                current_epoch_millis(),
                Uuid::new_v4()
            ));
            fs::rename(&result.path, &target).map_err(|e| e.to_string())?;
            eprintln!(
                "Moved unreadable subscription state to {}",
                target.display()
            );
            return Ok(result);
        };
        let mut ids = HashSet::new();
        for row in rows.drain(..) {
            if let Ok(mut record) = Record::from_json(row, false) {
                if !ids.insert(record.id.clone()) {
                    record.id = Uuid::new_v4().to_string()
                }
                result.records.push(record);
            }
        }
        Ok(result)
    }

    pub fn save(&self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?
        }
        let data = serde_json::to_vec_pretty(&State {
            version: 1,
            subscriptions: &self.records,
            pending_history: &self.pending_history,
        })
        .map_err(|e| e.to_string())?;
        write(&self.path, &data).map_err(|e| e.to_string())
    }

    pub fn append(&mut self, rows: Vec<Record>) -> Result<(), String> {
        let len = self.records.len();
        self.records.extend(rows);
        if let Err(e) = self.save() {
            self.records.truncate(len);
            return Err(e);
        }
        Ok(())
    }

    pub fn replace(&mut self, index: usize, row: Record) -> Result<(), String> {
        let old = std::mem::replace(&mut self.records[index], row);
        if let Err(e) = self.save() {
            self.records[index] = old;
            return Err(e);
        }
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<(), String> {
        let old = self.records.remove(index);
        if let Err(e) = self.save() {
            self.records.insert(index, old);
            return Err(e);
        }
        Ok(())
    }

    pub fn export(&self, path: &Path) -> Result<(), String> {
        let resolved = |p: &Path| -> Option<PathBuf> {
            Some(p.parent()?.canonicalize().ok()?.join(p.file_name()?))
        };
        if path == self.path
            || resolved(path) == resolved(&self.path)
            || (self.path.exists() && self.path.canonicalize().ok() == path.canonicalize().ok())
        {
            return Err("subscriptionsBackupDifferentFile".into());
        }
        let mut data = serde_json::to_value(State {
            version: 1,
            subscriptions: &self.records,
            pending_history: &[],
        })
        .map_err(|e| e.to_string())?;
        if let Some(rows) = data["subscriptions"].as_array_mut() {
            for row in rows.iter_mut().filter_map(Value::as_object_mut) {
                row.remove("id");
                row.remove("enabled");
                row.remove("createDirectory");
                if let Some(entries) = row.get_mut("pending").and_then(Value::as_array_mut) {
                    for entry in entries.iter_mut().filter_map(Value::as_object_mut) {
                        entry.remove("unverified");
                        entry.remove("selected");
                    }
                }
            }
        }
        let mut bytes = serde_json::to_vec_pretty(&data).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        if bytes.len() as u64 > BACKUP_LIMIT {
            return Err("subscriptionsBackupTooLarge".into());
        }
        write(path, &bytes).map_err(|e| e.to_string())
    }

    pub fn import(&mut self, path: &Path) -> Result<(usize, usize), String> {
        let file = fs::File::open(path).map_err(|e| e.to_string())?;
        let meta = file.metadata().map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("subscriptionsBackupChooseFile".into());
        }
        if meta.len() > BACKUP_LIMIT {
            return Err("subscriptionsBackupTooLarge".into());
        }
        let mut bytes = Vec::new();
        file.take(BACKUP_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 != meta.len() {
            return Err("subscriptionsBackupFileChanged".into());
        }
        let mut data: Value =
            serde_json::from_slice(&bytes).map_err(|_| "subscriptionsBackupInvalidJson")?;
        if data["version"] != 1 {
            return Err("Unsupported subscription backup version".into());
        }
        let rows = data["subscriptions"]
            .as_array_mut()
            .ok_or("subscriptionsBackupInvalidJson")?;
        let mut keys: HashSet<_> = self.records.iter().map(Record::key).collect();
        let mut added = Vec::new();
        let total = rows.len();
        for (i, row) in rows.drain(..).enumerate() {
            let record = Record::from_json(row, true)
                .map_err(|e| format!("Invalid backup entry {}: {e}", i + 1))?;
            if keys.insert(record.key()) {
                added.push(record)
            }
        }
        let count = added.len();
        if count > 0 {
            self.append(added)?
        }
        Ok((count, total - count))
    }
}
