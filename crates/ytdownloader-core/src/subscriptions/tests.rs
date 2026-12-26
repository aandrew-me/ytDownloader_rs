use super::*;
use serde_json::{Value, json};
use source::{Listing, parse_listing};
use std::fs;
use std::path::Path;
use tempfile::tempdir;

type Test = Result<(), Box<dyn std::error::Error>>;
const A: &str = "a1234567890";
const B: &str = "b1234567890";
const C: &str = "c1234567890";
const SOURCE: &str = "https://www.youtube.com/@example";

fn settings(dir: &Path) -> Settings {
    Settings {
        name: "  Channel  ".into(),
        interval_minutes: 60,
        directory: dir.display().to_string(),
        download_options: Options::default(),
    }
}

fn manager(dir: &Path, include: bool) -> Result<(Manager, String), String> {
    let mut store = Store::load(dir.join("subscriptions.json"))?;
    let row = Record::new(SOURCE, settings(dir), include)?;
    let id = row.id.clone();
    store.append(vec![row])?;
    Ok((Manager::new(store, Box::new(|_| {})), id))
}

fn entry(id: &str) -> Entry {
    Entry {
        id: id.into(),
        url: format!("https://www.youtube.com/watch?v={id}"),
        title: id.into(),
        unverified: false,
        selected: false,
    }
}

fn inspected(ids: &[&str], existing: Result<HashSet<String>, String>) -> Completion {
    Completion(Ok(Outcome::Inspected {
        listing: Some(Listing {
            complete: true,
            title: "Uploads".into(),
            entries: ids.iter().map(|id| entry(id)).collect(),
        }),
        existing,
    }))
}

#[test]
fn canonicalizes_collections_but_rejects_videos_ports_and_credentials() -> Test {
    assert_eq!(
        normalize_source(" youtube.com/@example/featured?utm=abc ")?,
        SOURCE
    );
    assert_eq!(
        normalize_source("https://m.youtube.com/@例子/shorts")?,
        "https://www.youtube.com/@%E4%BE%8B%E5%AD%90/shorts"
    );
    assert_eq!(
        normalize_source("https://youtu.be/abcd?list=PL_1&param=1")?,
        "https://www.youtube.com/playlist?list=PL_1"
    );
    assert_eq!(source::listing_url(SOURCE)?.0, format!("{SOURCE}/videos"));
    assert_eq!(
        source::listing_url("https://www.youtube.com/user/videos")?.0,
        "https://www.youtube.com/user/videos/videos"
    );
    let other = "https://example.org/@name?tab=uploads#latest";
    assert_eq!(normalize_source(other)?, other);
    for url in [
        "https://youtu.be/a1234567890",
        "https://youtube.com/watch?v=a",
        "https://youtube.com/@channel/playlists",
        "https://youtube.com/@%2f",
        "https://youtube.com/playlist?list=bad%20list",
        "https://youtube.com:443/@name",
        "http://u:p@domain.com",
        "file:///tmp/collection",
        "https://youtube.com/@",
    ] {
        assert!(normalize_source(url).is_err(), "{url}");
    }
    Ok(())
}

#[test]
fn mixed_listing_matches_electron_ids_and_excludes_unavailable_entries() -> Test {
    let data = json!({"entries":[null,{"id":A,"ie_key":"Youtube"},{"entries":[
        {"id":123,"url":"https://vimeo.com/123"},{"id":"123","webpage_url":"https://vimeo.com/123?q=a"},
        {"id":B,"live_status":"is_live"},{"id":C,"availability":"private"},
        {"id":"bad","url":"file:///bad"},{"id":"link","url":"https://user:pass@example.org"}
    ]}]});
    let listing = parse_listing(&serde_json::to_vec(&data)?, false)?;
    assert!(!listing.complete);
    assert_eq!(listing.entries.len(), 2);
    assert_eq!(listing.entries[0].url, entry(A).url);
    assert_eq!(
        listing.entries[1].id,
        "source-568f7485858f44946a2c90be15b0cdfa"
    );
    assert!(parse_listing(br#"{"entries":null}"#, false).is_err());
    assert!(parse_listing(br#"{"entries":[{"id":"no-url"}]}"#, false).is_err());
    Ok(())
}

#[test]
fn video_audio_and_language_options_are_constrained() -> Test {
    let mut opts = Options {
        quality: "1080".into(),
        format: "mkv".into(),
        codec: "h264".into(),
        frame_rate: "30".into(),
        audio_language: "pt-BR".into(),
        subtitles: "en".into(),
        ..Default::default()
    };
    opts.normalize();
    assert_eq!(
        opts.args(),
        [
            "-f",
            "bv+ba[language^=pt-BR]/b[language^=pt-BR]/bv*+ba/b",
            "-S",
            "res:1080,vcodec:h264,fps:30",
            "--merge-output-format",
            "mkv",
            "--recode-video",
            "mkv",
            "--write-subs",
            "--write-auto-subs",
            "--sub-langs",
            "en"
        ]
    );
    opts.media_type = "audio".into();
    opts.format = "mp3".into();
    opts.quality = "192".into();
    opts.audio_language = "en]/best".into();
    opts.normalize();
    assert_eq!(
        opts.args(),
        ["-x", "--audio-format", "mp3", "--audio-quality", "192K"]
    );
    opts.format = "wav".into();
    opts.normalize();
    assert_eq!(opts.quality, "best");
    Ok(())
}

#[test]
fn baseline_and_sequential_retry_queue_survive_restart() -> Test {
    let dir = tempdir()?;
    let (mut m, id) = manager(dir.path(), false)?;
    m.advance();
    m.finish(inspected(&[A], Ok(HashSet::new())));
    assert!(m.store.records[0].pending.is_empty());
    assert_eq!(m.store.records[0].settings.name, "Channel");
    let checked = m.store.records[0].last_checked_at.ok_or("no timestamp")?;
    assert!(m.next_due(checked + 3_599_999).is_none());
    assert!(m.next_due(checked + 3_600_000).is_some());
    m.action(Action::Check(id.clone()))?;
    m.advance();
    m.finish(inspected(&[A, B, B, C], Ok(HashSet::new())));
    m.advance();
    assert!(matches!(&m.active,Some(Active{job:Job::Download{entry_id,..},..}) if entry_id==B));
    assert_eq!(
        Store::load(m.store.path.clone())?.records[0].pending.len(),
        2
    );
    m.finish(Completion(Err("offline".into())));
    m.advance();
    assert!(matches!(&m.active,Some(Active{job:Job::Download{entry_id,..},..}) if entry_id==C));
    m.finish(Completion(Ok(Outcome::Downloaded(HistoryItem::default()))));
    assert!(m.next_due(current_epoch_millis()).is_none());
    assert_eq!(m.activity[&id].status, Status::Error("offline".into()));
    let mut restored = Manager::new(Store::load(m.store.path)?, Box::new(|_| {}));
    let pending = &restored.store.records[0].pending;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, B);
    restored.advance();
    assert!(matches!(
        restored.active,
        Some(Active {
            job: Job::Retry,
            ..
        })
    ));
    Ok(())
}

#[test]
fn manual_baseline_failure_and_attempt_backoff() -> Test {
    let dir = tempdir()?;
    let (mut m, id) = manager(dir.path(), true)?;
    m.store.records[0].settings.interval_minutes = 0;
    m.advance();
    m.finish(Completion(Err("offline".into())));
    assert!(!m.store.records[0].baseline_done);
    assert!(m.next_due(u64::MAX).is_none());
    m.action(Action::Check(id.clone()))?;
    m.advance();
    m.finish(inspected(&[A, B], Ok(HashSet::from([A.into()]))));
    assert_eq!(m.store.records[0].pending[0].id, B);
    m.advance();
    m.finish(Completion(Err("offline".into())));
    assert!(m.next_due(u64::MAX).is_none());
    let mut automatic = settings(dir.path());
    automatic.interval_minutes = 30;
    m.action(Action::Configure(id.clone(), automatic))?;
    m.action(Action::Check(id.clone()))?;
    m.advance();
    m.finish(inspected(&[A, B, C], Err("missing directory".into())));
    assert_eq!(m.store.records[0].pending.len(), 2);
    let at = m.activity[&id].attempted.ok_or("no attempt")?;
    assert!(m.next_due(at + 60_000).is_none());
    assert!(m.next_due(at + 1_800_000).is_some());
    Ok(())
}

#[test]
fn paused_scan_is_read_only_and_backfill_is_selective() -> Test {
    let dir = tempdir()?;
    let (mut m, id) = manager(dir.path(), true)?;
    m.advance();
    m.finish(inspected(&[A], Ok(HashSet::new())));
    m.advance();
    let cancel = m.active.as_ref().ok_or("no task")?.cancel.clone();
    m.action(Action::Enable(id.clone(), false))?;
    assert!(cancel.is_cancelled());
    m.finish(Completion(Ok(Outcome::Downloaded(HistoryItem::default()))));
    let before = fs::read(&m.store.path)?;
    m.action(Action::Scan(id.clone()))?;
    m.advance();
    m.finish(inspected(&[A, B, C], Ok(HashSet::from([C.into()]))));
    assert_eq!(
        m.activity[&id]
            .missing
            .as_ref()
            .ok_or("missing scan")?
            .len(),
        2
    );
    assert_eq!(fs::read(&m.store.path)?, before);
    assert!(
        m.action(Action::Backfill(id.clone(), HashSet::from([C.into()])))
            .is_err()
    );
    let (tx, rx) = mpsc::channel();
    m.notify = Box::new(move |event| {
        if let Event::Saved(key) = event {
            let _ = tx.send(key);
        }
    });
    m.action(Action::Backfill(id.clone(), HashSet::from([B.into()])))?;
    m.advance();
    m.finish(Completion(Ok(Outcome::Inspected {
        listing: None,
        existing: Err("offline".into()),
    })));
    assert!(matches!(&m.activity[&id].status, Status::Error(e) if e == "offline"));
    assert!(m.activity[&id].missing.is_some());
    assert!(m.queue.is_empty());
    assert!(rx.try_recv().is_err());
    let saved = Store::load(m.store.path.clone())?;
    assert_eq!(saved.records[0].pending.len(), 2);

    m.action(Action::Backfill(id.clone(), HashSet::from([B.into()])))?;
    m.advance();
    m.finish(Completion(Ok(Outcome::Inspected {
        listing: None,
        existing: Ok(HashSet::new()),
    })));
    m.advance();
    assert_eq!(rx.try_recv()?, "scanVideosQueued");
    assert!(m.activity[&id].missing.is_none());
    assert!(matches!(&m.active,Some(Active{job:Job::Download{entry_id,..},..}) if entry_id==B));
    m.finish(Completion(Err("offline".into())));
    assert!(m.next_due(current_epoch_millis()).is_none());
    assert!(matches!(m.next_due(u64::MAX), Some((_, Job::Retry))));
    let backup = dir.path().join("backup.json");
    m.store.export(&backup)?;
    let mut imported = Store::load(dir.path().join("imported.json"))?;
    imported.import(&backup)?;
    assert!(imported.records[0].pending.iter().all(|e| !e.selected));

    let mut m = Manager::new(Store::load(m.store.path)?, Box::new(|_| {}));
    m.advance();
    assert!(matches!(
        &m.active,
        Some(Active {
            job: Job::Retry,
            ..
        })
    ));
    m.finish(Completion(Ok(Outcome::Inspected {
        listing: None,
        existing: Ok(HashSet::new()),
    })));
    m.advance();
    assert!(
        matches!(&m.active, Some(Active { job: Job::Download { entry_id, .. }, .. }) if entry_id == B)
    );
    m.finish(Completion(Ok(Outcome::Downloaded(HistoryItem::default()))));
    m.advance();
    assert!(m.active.is_none());
    assert_eq!(m.store.records[0].pending[0].id, A);
    Ok(())
}

#[test]
fn unavailable_destinations_are_not_treated_as_empty() -> Test {
    let dir = tempdir()?;
    let path = dir.path().join("media");
    let inspect =
        |create| worker::existing_ids(&path, create, std::iter::empty(), &[], &CancelHandle::new());
    assert!(inspect(false).is_err());
    assert!(!path.exists());
    fs::write(&path, b"file")?;
    assert!(inspect(true).is_err());
    Ok(())
}

#[test]
fn verified_media_and_legacy_history_are_scoped_to_the_folder() -> Test {
    let dir = tempdir()?;
    let folder = dir.path().join("media");
    fs::create_dir_all(folder.join("nested"))?;
    fs::write(folder.join(format!("nested/clip [{A}].MP4")), b"a")?;
    fs::write(folder.join(format!("partial [{C}].mp4.part")), b"part")?;
    fs::write(folder.join(format!("caption [{C}].srt")), b"sub")?;
    let path = folder.join("legacy.mp3");
    fs::write(&path, b"audio")?;
    let outside = dir.path().join("legacy.mp3");
    fs::write(&outside, b"outside")?;
    let item = worker::verify_download(&folder, &entry(B), &serde_json::to_vec(&path)?)?;
    assert_eq!(item.file_size, 5);
    assert_eq!(item.format, "mp3");
    assert!(worker::verify_download(&folder, &entry(C), &serde_json::to_vec(&outside)?).is_err());
    let other = HistoryItem {
        file_path: outside.display().to_string(),
        url: entry(C).url,
        ..Default::default()
    };
    let ids = worker::existing_ids(
        &folder,
        false,
        [entry(A), entry(B), entry(C)].iter(),
        &[item, other],
        &CancelHandle::new(),
    )?;
    assert_eq!(ids, HashSet::from([A.into(), B.into()]));
    Ok(())
}

#[test]
fn backup_roundtrip_merges_paused_and_rechecks_queue_even_if_folder_fails() -> Test {
    let dir = tempdir()?;
    let backup = dir.path().join("backup.json");
    let (mut m, _) = manager(dir.path(), true)?;
    m.advance();
    m.finish(inspected(&[A, B, C], Ok(HashSet::from([C.into()]))));
    assert!(m.store.export(&m.store.path).is_err());
    m.store.export(&backup)?;
    let data: Value = serde_json::from_slice(&fs::read(&backup)?)?;
    let row = &data["subscriptions"][0];
    assert!(row.get("enabled").is_none() && row.get("id").is_none());
    assert_eq!(row["downloadOptions"]["type"], "video");
    let mut store = Store::load(dir.path().join("new.json"))?;
    assert_eq!(store.import(&backup)?, (1, 0));
    assert_eq!(store.import(&backup)?, (0, 1));
    let row = &store.records[0];
    assert!(!row.enabled && !row.baseline_done && row.last_checked_at.is_none());
    assert!(row.pending.iter().all(|e| e.unverified));
    assert!(!row.known_ids.contains(C));
    let id = row.id.clone();
    let mut m = Manager::new(store, Box::new(|_| {}));
    m.action(Action::Enable(id, true))?;
    m.advance();
    let partial = parse_listing(
        &serde_json::to_vec(&json!({"entries":[{"id":B},{"id":"unresolved"}]}))?,
        true,
    )?;
    m.finish(Completion(Ok(Outcome::Inspected {
        listing: Some(partial),
        existing: Err("offline".into()),
    })));
    let restored = Store::load(m.store.path.clone())?;
    assert!(
        restored.records[0]
            .pending
            .iter()
            .any(|e| e.id == A && e.unverified)
    );
    assert!(m.queue.is_empty());
    m.action(Action::Check(m.store.records[0].id.clone()))?;
    m.advance();
    m.finish(inspected(&[B, C], Err("offline".into())));
    let restored = Store::load(m.store.path)?;
    let row = &restored.records[0];
    assert!(!row.baseline_done && !row.known_ids.contains(A));
    assert_eq!(row.pending.len(), 1);
    assert_eq!(row.pending[0].id, B);
    assert!(!row.pending[0].unverified);
    Ok(())
}

#[test]
fn corrupt_state_quarantine_and_atomic_invalid_import() -> Test {
    let dir = tempdir()?;
    let path = dir.path().join("subscriptions.json");
    fs::write(&path, b"broken")?;
    let mut store = Store::load(path.clone())?;
    assert!(!path.exists());
    assert!(
        dir.path()
            .read_dir()?
            .flatten()
            .any(|e| e.path().extension().is_some_and(|ext| ext == "corrupt"))
    );
    let backup = dir.path().join("backup.json");
    for invalid in [
        json!(false),
        json!({"url":SOURCE,"directory":"relative"}),
        json!({"url":SOURCE,"directory":dir.path(),"intervalMinutes":-1}),
    ] {
        let data =
            json!({"version":1,"subscriptions":[{"url":SOURCE,"directory":dir.path()},invalid]});
        fs::write(&backup, serde_json::to_vec(&data)?)?;
        assert!(store.import(&backup).is_err());
        assert!(store.records.is_empty() && !path.exists());
    }
    Ok(())
}

#[test]
fn rejected_changes_never_reach_the_scheduler() -> Test {
    let dir = tempdir()?;
    let (mut m, id) = manager(dir.path(), true)?;
    let real = m.store.path.clone();
    m.store.path = dir.path().to_owned();
    assert!(m.action(Action::Enable(id.clone(), false)).is_err());
    assert!(m.action(Action::Remove(id.clone())).is_err());
    assert!(
        m.action(Action::Add(SOURCE.into(), settings(dir.path()), true))
            .is_err()
    );
    m.advance();
    m.finish(inspected(&[A], Ok(HashSet::new())));
    assert!(m.queue.is_empty() && m.store.records[0].pending.is_empty());
    assert!(m.store.records[0].enabled);
    m.store.path = real;
    m.store.save()?;
    assert!(!Store::load(m.store.path)?.records[0].baseline_done);
    Ok(())
}

#[test]
fn cancelled_worker_still_owns_slot_until_finish() -> Test {
    let dir = tempdir()?;
    let (mut m, id) = manager(dir.path(), false)?;
    let (tx, rx) = mpsc::channel();
    m.notify = Box::new(move |event| {
        if let Event::Changed { worker_active, .. } = event {
            let _ = tx.send(worker_active);
        }
    });
    m.advance();
    assert!(rx.try_recv()?);
    m.action(Action::Remove(id))?;
    m.advance();
    assert!(rx.try_recv()?);
    m.finish(Completion(Err("cancel".into())));
    m.advance();
    assert!(!rx.try_recv()?);
    Ok(())
}

#[test]
fn completion_replays_until_history_is_durable() -> Test {
    use crate::{history::DownloadHistory, logs::LogBuffer};
    let dir = tempdir()?;
    let (mut m, _) = manager(dir.path(), true)?;
    m.advance();
    m.finish(inspected(&[A], Ok(HashSet::new())));
    m.advance();
    m.finish(Completion(Ok(Outcome::Downloaded(HistoryItem::default()))));
    let store = Store::load(m.store.path)?;
    assert!(store.records[0].pending.is_empty());
    let (tx, rx) = mpsc::channel();
    let _restored = Manager::new(
        store,
        Box::new(move |event| {
            if let Event::History(item) = event {
                let _ = tx.send(*item);
            }
        }),
    );
    let item = rx.try_recv()?;
    let path = dir.path().join("history.json");
    let mut history = DownloadHistory::load_from(&path);
    history.enable_background_saves(LogBuffer::new())?;
    fs::create_dir(&path)?;
    let (tx, rx) = mpsc::channel();
    let ack = tx.clone();
    history.add_confirmed(item.clone(), move || {
        let _ = ack.send(());
    })?;
    assert!(history.flush().is_err());
    assert!(rx.try_recv().is_err());
    fs::remove_dir(&path)?;
    history.enable_background_saves(LogBuffer::new())?;
    history.add_confirmed(item.clone(), move || {
        let _ = tx.send(());
    })?;
    history.flush()?;
    rx.try_recv()?;
    let mut history = DownloadHistory::load_from(path);
    history.add_confirmed(item, || {})?;
    assert_eq!(history.items().len(), 1);
    Ok(())
}

#[test]
fn destination_initialization_survives_restart_until_inspected() -> Test {
    let dir = tempdir()?;
    let path = dir.path().join("subscriptions.json");
    let mut m = Manager::new(Store::load(path.clone())?, Box::new(|_| {}));
    m.action(Action::Add(
        SOURCE.into(),
        settings(&dir.path().join("new")),
        false,
    ))?;
    let id = m.store.records[0].id.clone();
    let (tx, rx) = mpsc::channel();
    let mut m = Manager::new(
        Store::load(path.clone())?,
        Box::new(move |event| {
            if let Event::Work(work) = event {
                let _ = tx.send(work.create_directory);
            }
        }),
    );
    m.advance();
    assert!(rx.try_recv()?);
    m.finish(inspected(&[], Err("offline".into())));
    assert!(Store::load(path.clone())?.records[0].create_directory);
    m.action(Action::Check(id.clone()))?;
    m.advance();
    assert!(rx.try_recv()?);
    m.finish(inspected(&[], Ok(HashSet::new())));
    assert!(!Store::load(path.clone())?.records[0].create_directory);
    m.action(Action::Directory(
        id.clone(),
        dir.path().join("changed").display().to_string(),
    ))?;
    assert!(Store::load(path.clone())?.records[0].create_directory);
    m.action(Action::Scan(id.clone()))?;
    m.advance();
    assert!(rx.try_recv()?);
    m.finish(inspected(&[], Ok(HashSet::new())));
    assert!(!Store::load(path)?.records[0].create_directory);
    m.action(Action::Check(id))?;
    m.advance();
    assert!(!rx.try_recv()?);
    Ok(())
}

#[test]
fn editor_replies_follow_their_own_writes() -> Test {
    let dir = tempdir()?;
    let (m, id) = manager(dir.path(), false)?;
    let (client, thread) = start(m.store.path, |_| {})?;
    let (tx, rx) = mpsc::channel();
    let folder = dir.path().display().to_string();
    client.send(Action::Directory(id.clone(), folder));
    let mut invalid = settings(dir.path());
    invalid.directory.clear();
    let first = tx.clone();
    client.send_with_reply(Action::Configure(id.clone(), invalid), move |ok| {
        let _ = first.send(ok);
    });
    client.send(Action::Directory(id.clone(), String::new()));
    client.send_with_reply(Action::Configure(id, settings(dir.path())), move |ok| {
        let _ = tx.send(ok);
    });
    client.stop();
    thread.join().map_err(|_| "coordinator failure")?;
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [false, true]);
    Ok(())
}
