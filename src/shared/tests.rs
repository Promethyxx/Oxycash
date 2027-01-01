use super::*;
use crate::layout;
use crate::layout::adopt_base;
use crate::layout::base_file;
use crate::settings::{Account, Service};

use std::collections::BTreeMap;

fn account(service: Service, token: &str) -> Option<Account> {
    Some(Account {
        service,
        token: token.into(),
    })
}

fn signed_in(name: &str) -> Config {
    let dir = std::env::temp_dir().join(format!("oxycash-base-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Config {
        data_dir: dir.to_string_lossy().into_owned(),
        ..Config::default()
    }
}

#[test]
fn the_reference_copy_survives_a_renewed_token() {
    let mut cfg = signed_in("renewed");
    cfg.cloud = account(Service::OneDrive, "first");
    write_base(&cfg, "default", "{}");
    cfg.cloud = account(Service::OneDrive, "second");
    assert_eq!(read_base(&cfg, "default").as_deref(), Some("{}"));
    cfg.folder = "elsewhere".into();
    assert_eq!(read_base(&cfg, "default"), None);
}

#[test]
fn a_reference_copy_of_an_earlier_version_is_still_read() -> std::io::Result<()> {
    let mut cfg = signed_in("legacy");
    let path = base_file(&cfg, "default");
    std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
    std::fs::write(&path, "42\n{}")?;
    cfg.cloud = account(Service::Dropbox, "token");
    assert_eq!(read_base(&cfg, "default"), None);
    cfg.cloud = account(Service::OneDrive, "token");
    assert_eq!(read_base(&cfg, "default").as_deref(), Some("{}"));
    Ok(())
}
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

const LOCAL: &str = r#"{"months":{},"categories":["local"]}"#;
const THEIRS: &str = r#"{"months":{},"categories":["theirs"]}"#;

#[derive(Clone, Copy, PartialEq)]
enum Puts {
    Accepted,
    Failing,
    Refused,
    /// Like the servers that never accept their own version tag
    TagRejected,
}

type Files = BTreeMap<String, String>;

struct Exchange {
    synced: Result<Synced, SyncError>,
    files: Files,
    /// The requests, head only
    requests: Vec<String>,
    referenced: bool,
}

fn answer(head: &str, body: String, files: &mut Files, puts: Puts) -> (&'static str, String) {
    let mut words = head.split_whitespace();
    let method = words.next().unwrap_or_default();
    let path = words.next().unwrap_or_default();
    let name = path.split("oxycash/").nth(1).unwrap_or_default();
    let conditional = head.to_lowercase().contains("if-match");
    match (method, puts) {
        ("PROPFIND", _) if path.ends_with("/oxycash_config/") && files.contains_key("old") => {
            ("207 Multi-Status", String::new())
        }
        ("PROPFIND", _) => ("404 Not Found", String::new()),
        ("MOVE", _) => {
            files.remove("old");
            ("201 Created", String::new())
        }
        ("GET", _) => match files.get(name) {
            Some(text) => ("200 OK\r\nETag: \"v1\"", text.clone()),
            None => ("404 Not Found", String::new()),
        },
        ("PUT", Puts::Failing) => ("500 Server Error", String::new()),
        ("PUT", Puts::Refused) => ("412 Precondition Failed", String::new()),
        ("PUT", Puts::TagRejected) if conditional => ("412 Precondition Failed", String::new()),
        ("PUT", _) => {
            files.insert(name.to_string(), body);
            ("201 Created", String::new())
        }
        _ => ("405 Method Not Allowed", String::new()),
    }
}

fn serve(files: Arc<Mutex<(Files, Vec<String>)>>, puts: Puts) -> std::io::Result<String> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", listener.local_addr()?);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() || line.len() <= 2 {
                    break;
                }
                if let Some(v) = line.to_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
                head.push_str(&line);
            }
            let mut sent = vec![0; length];
            if reader.read_exact(&mut sent).is_err() {
                continue;
            }
            let (status, body) = {
                let Ok(mut state) = files.lock() else { return };
                let (files, requests) = &mut *state;
                requests.push(head.clone());
                answer(
                    &head,
                    String::from_utf8_lossy(&sent).into_owned(),
                    files,
                    puts,
                )
            };
            let _ = write!(
                reader.get_mut(),
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Ok(url)
}

/// The files of a budget, as a server holds them.
fn stored(json: &str) -> Files {
    layout::split("default", json)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, text)| (format!("profiles/default/{name}"), text))
        .collect()
}

fn exchange(name: &str, files: Files, puts: Puts) -> Result<Exchange, Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("oxycash-sync-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let server = Arc::new(Mutex::new((files, Vec::new())));
    let cfg = Config {
        data_dir: dir.to_string_lossy().into_owned(),
        dav_url: serve(server.clone(), puts)?,
        dav_user: "u".into(),
        dav_pass: "p".into(),
        backup_webdav: false,
        ..Config::default()
    };
    let synced = sync_data(&Client::new(), &cfg, "default", LOCAL, false, 1);
    let referenced = base_file(&cfg, "default").exists();
    std::fs::remove_dir_all(dir)?;
    let (files, requests) = server.lock().map_err(|_| "server state")?.clone();
    Ok(Exchange {
        synced,
        files,
        requests,
        referenced,
    })
}

fn puts(requests: &[String]) -> usize {
    requests.iter().filter(|r| r.starts_with("PUT")).count()
}

#[test]
fn the_old_folder_is_moved_before_anything_is_written() -> Result<(), Box<dyn std::error::Error>> {
    let mut files = stored(THEIRS);
    files.insert("old".into(), String::new());
    let done = exchange("adopt", files, Puts::Accepted)?;
    assert!(done.synced.is_ok());
    let first = |method: &str| done.requests.iter().position(|r| r.starts_with(method));
    assert!(first("MOVE").is_some() && first("MOVE") < first("GET"));
    assert!(!done.files.contains_key("old"));
    Ok(())
}

#[test]
fn a_backup_is_not_sent_with_every_write() -> Result<(), Box<dyn std::error::Error>> {
    let (dir, server) = (
        std::env::temp_dir(),
        Arc::new(Mutex::new((stored(THEIRS), Vec::new()))),
    );
    let cfg = Config {
        data_dir: dir
            .join(format!("oxycash-nobackup-{}", std::process::id()))
            .to_string_lossy()
            .into_owned(),
        dav_url: serve(server.clone(), Puts::Accepted)?,
        dav_user: "u".into(),
        dav_pass: "p".into(),
        backup_webdav: true,
        ..Config::default()
    };
    let synced = sync_data(&Client::new(), &cfg, "default", LOCAL, false, 1);
    let _ = std::fs::remove_dir_all(&cfg.data_dir);
    assert!(synced.is_ok());
    let (files, _) = server.lock().map_err(|_| "server state")?.clone();
    assert!(!files.keys().any(|name| name.starts_with("backup/")));
    Ok(())
}

#[test]
fn a_failed_upload_keeps_no_reference() -> Result<(), Box<dyn std::error::Error>> {
    let done = exchange("upload", stored(THEIRS), Puts::Failing)?;
    assert_eq!(done.synced.err(), Some(SyncError::Server));
    assert!(!done.referenced);
    Ok(())
}

#[test]
fn a_truncated_server_copy_is_left_untouched() -> Result<(), Box<dyn std::error::Error>> {
    let mut files = stored(THEIRS);
    files.insert("profiles/default/2026.json".into(), "{\"na".into());
    let done = exchange("truncated", files, Puts::Accepted)?;
    assert_eq!(done.synced.err(), Some(SyncError::Unreadable));
    assert_eq!(puts(&done.requests), 0);
    assert!(!done.referenced);
    Ok(())
}

#[test]
fn a_server_copy_of_a_newer_version_is_left_untouched() -> Result<(), Box<dyn std::error::Error>> {
    let mut files = stored(THEIRS);
    files.insert(
        "profiles/default/2026.json".into(),
        r#"{"format":2}"#.into(),
    );
    let done = exchange("newer", files, Puts::Accepted)?;
    assert_eq!(done.synced.err(), Some(SyncError::Newer));
    assert_eq!(puts(&done.requests), 0);
    assert!(!done.referenced);
    Ok(())
}

fn on_server(slug: &str, json: &str, seal: bool) -> Files {
    layout::split(slug, json)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, text)| {
            let text = if seal {
                crate::security::seal::seal("sealer", &text).unwrap_or_default()
            } else {
                text
            };
            (format!("profiles/{slug}/{name}"), text)
        })
        .collect()
}

fn sealed_count(files: &Files) -> (usize, usize) {
    let data = files
        .iter()
        .filter(|(name, _)| name.starts_with("profiles/"));
    let sealed = data
        .clone()
        .filter(|(_, c)| c.starts_with(crate::security::seal::HEADER));
    (sealed.count(), data.count())
}

#[test]
fn a_passphrase_rewrites_the_server_copy_and_removing_it_does_too()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join(format!("oxycash-sealed-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let files = on_server("resealed", THEIRS, false);
    let server = Arc::new(Mutex::new((files, Vec::new())));
    let cfg = Config {
        data_dir: dir.to_string_lossy().into_owned(),
        dav_url: serve(server.clone(), Puts::Accepted)?,
        dav_user: "u".into(),
        dav_pass: "p".into(),
        backup_webdav: false,
        ..Config::default()
    };
    let state = || {
        server
            .lock()
            .map(|s| sealed_count(&s.0))
            .unwrap_or_default()
    };
    let run = || sync_data(&Client::new(), &cfg, "resealed", THEIRS, false, 1);
    crate::security::seal::set("resealed", Some("our shared passphrase"));
    assert_eq!(last_success(&cfg, "resealed"), None);
    assert!(run().is_ok());
    assert!(last_success(&cfg, "resealed").is_some());
    let (sealed, all) = state();
    assert!(all > 0 && sealed == all);
    assert!(run().is_ok());
    crate::security::seal::set("resealed", None);
    assert!(run().is_ok());
    assert_eq!(state(), (0, all));
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn a_sealed_server_copy_is_left_to_those_with_the_passphrase()
-> Result<(), Box<dyn std::error::Error>> {
    crate::security::seal::set("sealer", Some("a passphrase nobody else has"));
    let files = on_server("default", THEIRS, true);
    let done = exchange("stranger", files.clone(), Puts::Accepted)?;
    assert_eq!(done.synced.err(), Some(SyncError::Sealed));
    assert_eq!(done.files, files);
    assert!(!done.referenced);
    Ok(())
}

#[test]
fn a_device_writing_meanwhile_is_never_overwritten() -> Result<(), Box<dyn std::error::Error>> {
    let done = exchange("busy", stored(THEIRS), Puts::Refused)?;
    assert_eq!(done.synced.err(), Some(SyncError::Server));
    assert_eq!(done.files, stored(THEIRS));
    Ok(())
}

#[test]
fn a_server_rejecting_its_own_tag_is_still_written() -> Result<(), Box<dyn std::error::Error>> {
    let done = exchange("tag", stored(THEIRS), Puts::TagRejected)?;
    assert!(done.synced.is_ok());
    assert!(done.files.contains_key("oxycash_default.sync.json"));
    Ok(())
}

#[test]
fn a_single_file_of_an_earlier_version_is_split() -> Result<(), Box<dyn std::error::Error>> {
    let files = Files::from([("oxycash_default.json".into(), THEIRS.into())]);
    let done = exchange("legacy", files, Puts::Accepted)?;
    assert!(done.synced.is_ok());
    let config = done.files.get("profiles/default/config.json");
    assert!(config.is_some_and(|c| c.contains("local") && c.contains("theirs")));
    assert!(done.files.contains_key("oxycash_default.json"));
    Ok(())
}

#[test]
fn monthly_files_on_the_server_are_gathered() -> Result<(), Box<dyn std::error::Error>> {
    let mut files = stored(THEIRS);
    files.remove("profiles/default/2026.json");
    files.insert(
        "profiles/default/2026/02.json".into(),
        r#"{"name":"February","fixes":[{"name":"rent"}]}"#.into(),
    );
    let done = exchange("months", files, Puts::Accepted)?;
    assert!(done.synced.is_ok());
    let months = done.files.get("profiles/default/2026.json");
    assert!(months.is_some_and(|m| m.contains("rent")));
    Ok(())
}

#[test]
fn a_year_folder_on_the_server_becomes_one_file() -> Result<(), Box<dyn std::error::Error>> {
    let mut files = stored(THEIRS);
    files.remove("profiles/default/2026.json");
    files.insert(
        "profiles/default/2026/months.json".into(),
        r#"{"FEB":{"name":"February","fixes":[{"name":"rent"}]}}"#.into(),
    );
    files.insert(
        "profiles/default/2026/frais.json".into(),
        r#"{"fixes":[{"name":"insurance","monthly":[1,1,1,1,1,1,1,1,1,1,1,1]}],"ponctuels":[],"retraits":[]}"#.into(),
    );
    let done = exchange("folder", files, Puts::Accepted)?;
    assert!(done.synced.is_ok());
    let year = done.files.get("profiles/default/2026.json");
    assert!(year.is_some_and(|y| y.contains("rent") && y.contains("insurance")));
    // Nothing is removed from the server
    assert!(done.files.contains_key("profiles/default/2026/months.json"));
    assert!(done.files.contains_key("profiles/default/2026/frais.json"));
    Ok(())
}

#[test]
fn a_reference_copy_moves_into_its_profile() -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("oxycash-base-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let cfg = Config {
        data_dir: dir.to_string_lossy().into_owned(),
        ..Config::default()
    };
    std::fs::write(dir.join(".oxycash_peter-2027.base.json"), "1\n{}")?;
    adopt_base(&cfg, "peter-2027");
    assert!(dir.join("sync/peter/2027/last_sync.json").is_file());
    assert!(base_file(&cfg, "peter-2027").is_file());
    forget_base(&cfg, "peter-2027");
    assert!(!dir.join("sync/peter/2027").exists());
    std::fs::remove_dir_all(dir)
}

#[test]
fn a_missing_file_is_not_a_removal() -> Result<(), Box<dyn std::error::Error>> {
    let mut files = stored(THEIRS);
    files.remove("profiles/default/config.json");
    let done = exchange("missing", files, Puts::Accepted)?;
    let merged = done.synced.map(|s| s.merged).unwrap_or_default();
    assert!(merged.contains("local"));
    Ok(())
}

#[test]
fn an_empty_local_copy_takes_the_server_one_on_opening() {
    let empty = AppData::new_empty().to_json();
    let restored = reconcile(Some(THEIRS), &empty, THEIRS, true);
    assert_eq!(restored.map(|r| r.local).as_deref(), Some(THEIRS));
}

#[test]
fn a_conflict_leaves_each_side_its_value_until_settled() -> Result<(), &'static str> {
    let budget = |bank: f64| {
        let mut data = AppData::new_empty();
        let month = data.months.entry("JAN".into()).or_default();
        month.fixed.push(crate::model::Line {
            id: "1".into(),
            bank: bank.into(),
            ..crate::model::Line::new("rent")
        });
        data.to_json()
    };
    let (base, local, server) = (budget(1.0), budget(2.0), budget(3.0));
    let outcome = reconcile(Some(&base), &local, &server, false).ok_or("unreadable")?;
    assert_eq!(outcome.conflicts.len(), 1);
    assert!(same(&outcome.local, &local));
    assert!(same(&outcome.remote, &server));
    assert!(same(outcome.base.as_deref().unwrap_or_default(), &base));
    Ok(())
}

#[test]
fn read_errors_are_told_apart() {
    let get = |code| Error::Status {
        action: "GET",
        code,
    };
    for (error, kind) in [
        (get(401), SyncError::Refused),
        (Error::status(400).context("dropbox"), SyncError::Refused),
        (get(503), SyncError::Server),
        (Error::PasswordMissing, SyncError::Refused),
        (Error::from("error sending request"), SyncError::Unreachable),
    ] {
        assert_eq!(SyncError::from_read(&error), kind, "{error}");
    }
}
