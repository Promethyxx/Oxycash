// oxycash-rs - shared.rs
// One synchronisation of a profile: read the server, merge, write back.
use crate::error::Error;
use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use sha2::{Digest, Sha256};

use reqwest::blocking::Client;
use serde_json::Value;

use crate::cloud::merge::{Conflict, merge, patch, split};
use crate::cloud::remote::SEEN_FILE;
use crate::cloud::remote::{Tags, Target, Written};
use crate::cloud::webdav::log_dav;
use crate::layout;
use crate::model::AppData;
use crate::profiles::is_empty_data;
use crate::security::crypt;
use crate::settings::{Config, base_dir};
use crate::years;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SyncError {
    Unreachable,
    Refused,
    Server,
    Unreadable,
    Newer,
    Sealed,
}

impl SyncError {
    /// Translation key of the message shown to the user.
    pub fn key(self) -> &'static str {
        match self {
            Self::Unreachable => "t_sync_unreachable",
            Self::Refused => "t_sync_refused",
            Self::Server => "t_sync_server",
            Self::Unreadable => "t_sync_unreadable",
            Self::Newer => "lock_newer",
            Self::Sealed => "sync_phrase_needed",
        }
    }

    fn from_read(error: &Error) -> Self {
        // Dropbox answers 400 to a revoked sign-in
        match error.code() {
            Some(400 | 401 | 403) => Self::Refused,
            Some(_) => Self::Server,
            None if error.is_password_missing() => Self::Refused,
            None => Self::Unreachable,
        }
    }
}

pub struct Synced {
    pub slug: String,
    /// Which server and folder `merged` came from
    pub target: u64,
    pub sent: String,
    pub merged: String,
    /// What to keep as the reference once `merged` is stored
    pub base: Option<String>,
    pub conflicts: Vec<Conflict>,
}

struct Reconciled {
    local: String,
    remote: String,
    base: Option<String>,
    conflicts: Vec<Conflict>,
}

impl Reconciled {
    fn agreed(json: String) -> Self {
        Self {
            local: json.clone(),
            remote: json.clone(),
            base: Some(json),
            conflicts: Vec::new(),
        }
    }
}

fn text(value: serde_json::Value) -> Option<String> {
    Some(serde_json::from_value::<AppData>(value).ok()?.to_json())
}

/// The budget as a comparable value, in the current format.
fn value(json: &str) -> Option<Value> {
    serde_json::to_value(AppData::from_json(json).ok()?).ok()
}

pub fn same(a: &str, b: &str) -> bool {
    value(a) == value(b)
}

/// Apply to `local` what changed between `base` and `remote`.
pub fn combine(base: &str, local: &str, remote: &str) -> Option<String> {
    let base = value(base).unwrap_or(Value::Null);
    let merged = merge(&base, &value(local)?, &value(remote)?);
    text(merged)
}

/// Settle conflicts in the reference copy, so that the next exchange no longer finds them.
pub fn settle_base(cfg: &Config, doc: &str, conflicts: &[Conflict]) {
    let Some(mut base) = read_base(cfg, doc).and_then(|json| value(&json)) else {
        return;
    };
    for conflict in conflicts {
        patch(&mut base, &conflict.path, conflict.remote.as_ref());
    }
    if let Some(json) = text(base) {
        write_base(cfg, doc, &json);
    }
}

pub fn target_key(cfg: &Config, slug: &str) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    cfg.targets(slug).first()?.key().hash(&mut hasher);
    Some(hasher.finish())
}

/// What a reference copy belongs to. It has to stay the same from one run and one build to
/// the next, so it holds no sign-in token.
pub fn target_id(target: &Target) -> String {
    let name = match target {
        Target::Dav(_) => target.key(),
        Target::Dropbox { folder, .. } => format!("dropbox {folder}"),
        Target::OneDrive { folder, .. } => format!("onedrive {folder}"),
        Target::Google { folder, .. } => format!("google {folder}"),
    };
    let digest = Sha256::digest(name.as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Whether a reference copy kept by 3.9.0 or earlier belongs to `target`. OneDrive replaces
/// its token, so the old mark cannot be recomputed for it.
fn legacy_base(target: &Target, mark: &str) -> bool {
    let mut hasher = DefaultHasher::new();
    target.key().hash(&mut hasher);
    mark.parse::<u64>()
        .is_ok_and(|mark| mark == hasher.finish() || matches!(target, Target::OneDrive { .. }))
}

const SUCCESS_FILE: &str = "last_success";

fn note_success(cfg: &Config, slug: &str, ts: u64) {
    let root = sync_root(cfg, slug);
    let written = std::fs::create_dir_all(&root)
        .and_then(|()| std::fs::write(root.join(SUCCESS_FILE), ts.to_string()));
    if let Err(e) = written {
        log_dav(cfg, &format!("sync: keep the time of success failed: {e}"));
    }
}

/// When the server last agreed with this device, in local time.
pub fn last_success(cfg: &Config, slug: &str) -> Option<String> {
    let text = std::fs::read_to_string(sync_root(cfg, slug).join(SUCCESS_FILE)).ok()?;
    let time = jiff::Timestamp::from_second(text.trim().parse().ok()?).ok()?;
    let local = time.to_zoned_datetime(jiff::tz::TimeZone::system());
    Some(local.strftime("%Y-%m-%d %H:%M").to_string())
}

pub const BASE_FILE: &str = "last_sync.json";

pub const SYNC_FOLDER: &str = "sync";

/// Where the sync files of a profile are kept, apart from its data.
pub fn sync_root(cfg: &Config, slug: &str) -> PathBuf {
    base_dir(cfg).join(SYNC_FOLDER).join(slug)
}

pub fn sync_dir(cfg: &Config, doc: &str) -> PathBuf {
    let (slug, year) = years::split_doc(doc);
    sync_root(cfg, slug).join(year.to_string())
}

fn base_file(cfg: &Config, doc: &str) -> PathBuf {
    sync_dir(cfg, doc).join(BASE_FILE)
}

/// Move the reference copy that earlier versions kept elsewhere, and drop what
/// they kept of the servers inside the profile.
pub fn adopt_base(cfg: &Config, doc: &str) {
    let new = base_file(cfg, doc);
    let (slug, year) = years::split_doc(doc);
    let in_profile = layout::profile_dir(cfg, slug)
        .join(year.to_string())
        .join(BASE_FILE);
    let at_root = base_dir(cfg).join(format!(".oxycash_{doc}.base.json"));
    for old in [&in_profile, &at_root] {
        if old.is_file() && !new.exists() {
            move_file(cfg, old, &new);
        }
    }
    forget_seen(&in_profile);
    // Only succeeds once the folder is empty
    if let Some(folder) = in_profile.parent() {
        let _ = std::fs::remove_dir(folder);
    }
}

fn move_file(cfg: &Config, from: &Path, to: &Path) {
    let moved = to
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::rename(from, to));
    if let Err(e) = moved {
        log_dav(cfg, &format!("sync: move reference copy failed: {e}"));
    }
}

/// Folders only go once empty.
fn prune(path: &Path) {
    for dir in path.ancestors().skip(1).take(2) {
        let _ = std::fs::remove_dir(dir);
    }
}

fn read_base(cfg: &Config, slug: &str) -> Option<String> {
    let targets = cfg.targets(slug);
    let target = targets.first()?;
    let text = crypt::read(&base_file(cfg, slug)).ok()?;
    let (mark, json) = text.split_once('\n')?;
    (mark == target_id(target) || legacy_base(target, mark)).then(|| json.to_string())
}

pub fn write_base(cfg: &Config, slug: &str, json: &str) {
    let targets = cfg.targets(slug);
    let Some(target) = targets.first() else {
        return;
    };
    let id = target_id(target);
    let path = base_file(cfg, slug);
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| crypt::write(years::split_doc(slug).0, &path, &format!("{id}\n{json}")));
    if let Err(e) = written {
        log_dav(cfg, &format!("sync: keep reference copy failed: {e}"));
    }
}

pub fn move_base(cfg: &Config, from: &str, to: &str) {
    let (from, to) = (base_file(cfg, from), base_file(cfg, to));
    forget_seen(&from);
    if from.exists() {
        move_file(cfg, &from, &to);
        prune(&from);
    }
}

pub fn forget_base(cfg: &Config, slug: &str) {
    let path = base_file(cfg, slug);
    let _ = std::fs::remove_file(&path);
    forget_seen(&path);
    prune(&path);
}

/// Remove what was kept of the servers next to a reference copy.
fn forget_seen(base: &Path) {
    let Some(entries) = base.parent().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(SEEN_FILE) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// An unreachable server is logged once, not at every attempt.
fn log_once(cfg: &Config, message: &str) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    if let Ok(mut last) = LAST.lock()
        && *last != message
    {
        log_dav(cfg, message);
        *last = message.to_string();
    }
}

fn reconcile(base: Option<&str>, local: &str, remote: &str, loading: bool) -> Option<Reconciled> {
    // A missing local file must not empty the server copy
    if loading && (base.is_none() || is_empty_data(local)) {
        return value(remote).map(|_| Reconciled::agreed(remote.to_string()));
    }
    let base = base.and_then(value).unwrap_or(Value::Null);
    let parts = split(&base, &value(local)?, &value(remote)?);
    Some(Reconciled {
        local: text(parts.local)?,
        remote: text(parts.remote)?,
        base: text(parts.base),
        conflicts: parts.conflicts,
    })
}

/// Servers get their backup when the app closes. Android may stop it without
/// closing, so the first write of each document in a run is backed up there too.
fn backup_after_write(client: &Client, cfg: &Config, target: &Target, json: &str) {
    static DONE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    if cfg!(target_os = "android")
        && cfg.backup_webdav
        && DONE
            .lock()
            .is_ok_and(|mut done| done.insert(target.key() + target.document()))
    {
        target.backup(client, json, cfg);
    }
}

fn mirror(client: &Client, cfg: &Config, mirrors: &[&Target], json: &str, ts: u64) {
    for target in mirrors {
        let known = match target.read(client, cfg, json) {
            Ok(Some(found)) if found.newer || found.sealed => continue,
            Ok(Some(found)) => Some(found.tags),
            Ok(None) => Some(Tags::new()),
            Err(_) => None,
        };
        if target.write(client, json, known.as_ref(), cfg) == Written::Done {
            target.write_marker(client, ts, cfg);
            backup_after_write(client, cfg, target, json);
        }
    }
}

/// `loading` is the first exchange after opening a profile.
pub fn sync_data(
    client: &Client,
    cfg: &Config,
    slug: &str,
    local: &str,
    loading: bool,
    ts: u64,
) -> Result<Synced, SyncError> {
    let targets = cfg.targets(slug);
    let (Some((primary, mirrors)), Some(key)) = (targets.split_first(), target_key(cfg, slug))
    else {
        return Err(SyncError::Unreachable);
    };
    let mirrors: Vec<&Target> = mirrors
        .iter()
        .filter(|target| target.adopt(client, cfg).is_ok())
        .collect();
    if let Err(e) = primary.adopt(client, cfg) {
        log_once(cfg, &format!("sync: {e}"));
        if !loading {
            mirror(client, cfg, &mirrors, local, ts);
        }
        return Err(SyncError::from_read(&e));
    }
    let base = read_base(cfg, slug);
    let done = |outcome: Reconciled| {
        note_success(cfg, years::split_doc(slug).0, ts);
        Ok(Synced {
            slug: slug.to_string(),
            target: key,
            sent: local.to_string(),
            merged: outcome.local,
            base: outcome.base,
            conflicts: outcome.conflicts,
        })
    };
    let keep = |outcome: &Reconciled| {
        // Nothing foreign in it: the local copy already holds this reference
        if same(&outcome.local, local)
            && let Some(base) = &outcome.base
        {
            write_base(cfg, slug, base);
        }
    };

    let mut rejected = None;
    for attempt in 0..3 {
        let found = match primary.read(client, cfg, base.as_deref().unwrap_or(local)) {
            Ok(found) => found,
            Err(e) => {
                log_once(cfg, &format!("sync: {e}"));
                if !loading {
                    mirror(client, cfg, &mirrors, local, ts);
                }
                return Err(SyncError::from_read(&e));
            }
        };
        if found.as_ref().is_some_and(|snapshot| snapshot.newer) {
            log_once(cfg, "sync: server copy of a newer version, left untouched");
            return Err(SyncError::Newer);
        }
        if found.as_ref().is_some_and(|snapshot| snapshot.sealed) {
            log_once(
                cfg,
                "sync: encrypted server copy, passphrase missing or wrong",
            );
            return Err(SyncError::Sealed);
        }
        let seen = found.as_ref().map(|snapshot| snapshot.json.clone());
        let (outcome, known) = match found {
            None if is_empty_data(local) && base.is_none() => {
                return done(Reconciled::agreed(local.to_string()));
            }
            None => (Reconciled::agreed(local.to_string()), Tags::new()),
            Some(found) => {
                let Some(outcome) = reconcile(base.as_deref(), local, &found.json, loading) else {
                    log_once(cfg, "sync: unreadable server copy, left untouched");
                    return Err(SyncError::Unreadable);
                };
                // A single file of an earlier version is split even without any change
                if same(&outcome.remote, &found.json) && !found.legacy {
                    keep(&outcome);
                    return done(outcome);
                }
                (outcome, found.tags)
            }
        };
        // Some servers never accept their own version tag: overwrite only if nobody else wrote
        let known = (attempt != 2 || rejected.as_ref() != Some(&seen)).then_some(&known);
        match primary.write(client, &outcome.remote, known, cfg) {
            Written::Done => {
                primary.write_marker(client, ts, cfg);
                backup_after_write(client, cfg, primary, &outcome.remote);
                mirror(client, cfg, &mirrors, &outcome.remote, ts);
                keep(&outcome);
                return done(outcome);
            }
            Written::Conflict => rejected = Some(seen),
            Written::Failed => return Err(SyncError::Server),
        }
    }
    Err(SyncError::Server)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::collections::BTreeMap;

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
        cfg.onedrive_token = "first".into();
        write_base(&cfg, "default", "{}");
        cfg.onedrive_token = "second".into();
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
        cfg.dropbox_token = "token".into();
        assert_eq!(read_base(&cfg, "default"), None);
        cfg.dropbox_token.clear();
        cfg.onedrive_token = "token".into();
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

    fn exchange(
        name: &str,
        files: Files,
        puts: Puts,
    ) -> Result<Exchange, Box<dyn std::error::Error>> {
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
    fn the_old_folder_is_moved_before_anything_is_written() -> Result<(), Box<dyn std::error::Error>>
    {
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
    fn a_server_copy_of_a_newer_version_is_left_untouched() -> Result<(), Box<dyn std::error::Error>>
    {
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
}
