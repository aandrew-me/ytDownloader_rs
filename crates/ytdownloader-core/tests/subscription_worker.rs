//! Exercise scheduler, subprocess arguments, persistence and history without network access.
use std::{env, path::Path, process::Command, sync::mpsc, time::Duration};
use ytdownloader_core::binaries::BinaryPaths;
use ytdownloader_core::config::{AppConfig, ProxyPolicy};
use ytdownloader_core::subscriptions::{self, Action, Event, Runtime, Settings, Status};

#[test]
fn subscription_worker_records_verified_files_then_skips_them()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let runner = temp
        .path()
        .join(format!("runner{}", env::consts::EXE_SUFFIX));
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/subscription_runner.rs");
    let status = Command::new("rustc")
        .arg(fixture)
        .arg("-o")
        .arg(&runner)
        .status()?;
    assert!(status.success());

    let state = temp.path().join("subscriptions.json");
    let (tx, rx) = mpsc::channel();
    let (client, thread) = subscriptions::start(state.clone(), move |event| {
        let _ = tx.send(event);
    })?;
    client.send(Action::Add(
        "youtube.com/@sample".into(),
        Settings {
            directory: temp.path().join("new/media").display().to_string(),
            name: String::new(),
            interval_minutes: 60,
            download_options: Default::default(),
        },
        true,
    ));
    let mut history = Vec::new();
    let mut scanning = false;
    loop {
        match rx.recv_timeout(Duration::from_secs(15))? {
            Event::Work(work) => client.finish(work.run(Runtime {
                binaries: BinaryPaths {
                    yt_dlp: Some(runner.clone()),
                    ..Default::default()
                },
                config: AppConfig::default(),
                proxy: ProxyPolicy::Direct,
                history: Default::default(),
            })),
            Event::History(item) => {
                client.history_saved(item.id.clone());
                history.push(*item);
            }
            Event::Error(e) | Event::LoadFailed(e) => return Err(e.into()),
            Event::Changed { rows, .. } if !rows.is_empty() => {
                let row = &rows[0];
                if let Status::Error(e) = &row.status {
                    return Err(e.clone().into());
                }
                if row.status != Status::Idle || row.last_checked_at.is_none() {
                    continue;
                }
                if scanning {
                    assert!(
                        row.missing
                            .as_ref()
                            .is_some_and(|entries| entries.is_empty())
                    );
                    break;
                }
                assert_eq!(row.pending_count, 0);
                assert_eq!(row.title, "Sample");
                scanning = true;
                client.send(Action::Scan(row.id.clone()));
            }
            _ => {}
        }
    }
    client.stop();
    thread.join().map_err(|_| "coordinator failure")?;
    assert_eq!(history.len(), 1);
    let item = &history[0];
    assert_eq!(item.title, "Clip");
    assert_eq!(item.format, "mp4");
    assert_eq!(item.file_size, 13);
    assert!(Path::new(&item.file_path).is_file());
    let stored: serde_json::Value = serde_json::from_slice(&std::fs::read(state)?)?;
    assert_eq!(stored["subscriptions"][0]["pending"], serde_json::json!([]));
    assert!(stored.get("pendingHistory").is_none());
    Ok(())
}
