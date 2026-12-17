// oxycash-rs - shared.rs
// One synchronisation of a profile: read the server, merge, write back.
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Mutex;

use reqwest::blocking::Client;
use serde_json::Value;

use crate::config::{Config, base_dir};
use crate::crypt;
use crate::merge::merge;
use crate::model::AppData;
use crate::profiles::is_empty_data;
use crate::remote::{Expect, Target, Written};
use crate::webdav::log_dav;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SyncError {
    Unreachable,
    Refused,
    Server,
    Unreadable,
}

impl SyncError {
    /// Translation key of the message shown to the user.
    pub fn key(self) -> &'static str {
        match self {
            Self::Unreachable => "t_sync_unreachable",
            Self::Refused => "t_sync_refused",
            Self::Server => "t_sync_server",
            Self::Unreadable => "t_sync_unreadable",
        }
    }

    fn from_read(detail: &str) -> Self {
        // Dropbox answers 400 to a revoked sign-in
        let refused = ["HTTP 400", "HTTP 401", "HTTP 403", "password missing"];
        if refused.iter().any(|s| detail.contains(s)) {
            Self::Refused
        } else if detail.contains("unreadable") {
            Self::Unreadable
        } else if detail.contains("HTTP ") {
            Self::Server
        } else {
            Self::Unreachable
        }
    }
}

pub struct Synced {
    pub slug: String,
    /// Which server and folder `merged` came from
    pub target: u64,
    pub sent: String,
    pub merged: String,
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
    Some(serde_json::from_value::<AppData>(merged).ok()?.to_json())
}

pub fn target_key(cfg: &Config, slug: &str) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    cfg.targets(slug).first()?.key().hash(&mut hasher);
    Some(hasher.finish())
}

fn base_file(cfg: &Config, slug: &str) -> PathBuf {
    base_dir(cfg).join(format!(".oxycash_{slug}.base.json"))
}

fn read_base(cfg: &Config, slug: &str, target: u64) -> Option<String> {
    let text = crypt::read(&base_file(cfg, slug)).ok()?;
    let (key, json) = text.split_once('\n')?;
    (key.parse() == Ok(target)).then(|| json.to_string())
}

pub fn write_base(cfg: &Config, slug: &str, target: u64, json: &str) {
    if let Err(e) = crypt::write(&base_file(cfg, slug), &format!("{target}\n{json}")) {
        log_dav(cfg, &format!("sync: keep reference copy failed: {e}"));
    }
}

pub fn move_base(cfg: &Config, from: &str, to: &str) {
    let (from, to) = (base_file(cfg, from), base_file(cfg, to));
    if from.exists()
        && let Err(e) = std::fs::rename(&from, &to)
    {
        log_dav(cfg, &format!("sync: move reference copy failed: {e}"));
    }
}

pub fn forget_base(cfg: &Config, slug: &str) {
    let _ = std::fs::remove_file(base_file(cfg, slug));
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

fn reconcile(base: Option<&str>, local: &str, remote: &str, loading: bool) -> Option<String> {
    // A missing local file must not empty the server copy
    if loading && is_empty_data(local) {
        return value(remote).map(|_| remote.to_string());
    }
    // Without a reference copy, both sides still bring their own changes in
    combine(base.unwrap_or_default(), local, remote)
}

fn mirror(client: &Client, cfg: &Config, mirrors: &[Target], json: &str, ts: u64) {
    for target in mirrors {
        // Write only over what is still there: another device may have written meanwhile
        let expect = match target.read(client) {
            Ok(Some((text, _))) if same(&text, json) => continue,
            Ok(found) => found
                .and_then(|(_, version)| version)
                .map_or(Expect::Any, Expect::Version),
            Err(_) => Expect::Any,
        };
        if target.write(client, json, &expect, cfg) == Written::Done {
            target.write_marker(client, ts, cfg);
            if cfg.backup_webdav {
                target.backup(client, json, cfg);
            }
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
    let base = read_base(cfg, slug, key);
    let done = |merged: String| {
        Ok(Synced {
            slug: slug.to_string(),
            target: key,
            sent: local.to_string(),
            merged,
        })
    };

    let mut rejected = None;
    for attempt in 0..3 {
        let found = match primary.read(client) {
            Ok(found) => found,
            Err(e) => {
                log_once(cfg, &format!("sync: {e}"));
                if !loading {
                    mirror(client, cfg, mirrors, local, ts);
                }
                return Err(SyncError::from_read(&e));
            }
        };
        let seen = found.as_ref().map(|(remote, _)| remote.clone());
        let (merged, expect) = match found {
            None if is_empty_data(local) && base.is_none() => return done(local.to_string()),
            None => (local.to_string(), Expect::Absent),
            Some((remote, version)) => {
                let Some(merged) = reconcile(base.as_deref(), local, &remote, loading) else {
                    log_once(cfg, "sync: unreadable server copy, left untouched");
                    return Err(SyncError::Unreadable);
                };
                if same(&merged, &remote) {
                    // Nothing foreign in it: the local copy already holds this reference
                    if same(&merged, local) {
                        write_base(cfg, slug, key, &merged);
                    }
                    return done(merged);
                }
                (merged, version.map_or(Expect::Any, Expect::Version))
            }
        };
        // Some servers never accept their own version tag: overwrite only if nobody else wrote
        let expect = if attempt == 2 && rejected.as_ref() == Some(&seen) {
            // Re-read just before giving up on conditions: overwrite only the exact copy seen
            match primary.read(client) {
                Ok(found)
                    if found.as_ref().map(|(remote, _)| remote.as_str()) == seen.as_deref() =>
                {
                    Expect::Any
                }
                _ => return Err(SyncError::Server),
            }
        } else {
            expect
        };
        match primary.write(client, &merged, &expect, cfg) {
            Written::Done => {
                primary.write_marker(client, ts, cfg);
                if cfg.backup_webdav {
                    primary.backup(client, &merged, cfg);
                }
                mirror(client, cfg, mirrors, &merged, ts);
                if same(&merged, local) {
                    write_base(cfg, slug, key, &merged);
                }
                return done(merged);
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

    use crate::dropbox::tests::serve;

    const OK: &str = "200 OK\r\nETag: \"v1\"";
    const CHANGED: &str = "412 Precondition Failed";
    const EMPTY: &str = r#"{"months":{}}"#;
    const LOCAL: &str = r#"{"months":{},"categories":["local"]}"#;
    const THEIRS: &str = r#"{"months":{},"categories":["theirs"]}"#;

    type Exchange = (Result<Synced, SyncError>, Vec<String>, bool);

    fn exchange(
        name: &str,
        answers: Vec<(&'static str, &'static str)>,
    ) -> Result<Exchange, Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!("oxycash-sync-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let (api, server) = serve(answers)?;
        let cfg = Config {
            data_dir: dir.to_string_lossy().into_owned(),
            dav_url: api.content_url.trim_end_matches("/content").into(),
            dav_user: "u".into(),
            dav_pass: "p".into(),
            backup_webdav: false,
            ..Config::default()
        };
        let synced = sync_data(&Client::new(), &cfg, "default", LOCAL, false, 1);
        let requests = server.join().map_err(|_| "server thread")??;
        let referenced = base_file(&cfg, "default").exists();
        std::fs::remove_dir_all(dir)?;
        Ok((synced, requests, referenced))
    }

    fn overwrites(requests: &[String]) -> usize {
        requests
            .iter()
            .filter(|r| r.starts_with("PUT") && !r.to_lowercase().contains("if-match"))
            .count()
    }

    #[test]
    fn a_failed_upload_keeps_no_reference() -> Result<(), Box<dyn std::error::Error>> {
        let (synced, _, referenced) =
            exchange("upload", vec![(OK, THEIRS), ("500 Server Error", "")])?;
        assert_eq!(synced.err(), Some(SyncError::Server));
        assert!(!referenced);
        Ok(())
    }

    #[test]
    fn a_truncated_server_copy_is_left_untouched() -> Result<(), Box<dyn std::error::Error>> {
        let (synced, requests, referenced) = exchange("truncated", vec![(OK, r#"{"mont"#)])?;
        assert_eq!(synced.err(), Some(SyncError::Unreadable));
        assert_eq!(requests.len(), 1);
        assert!(!referenced);
        Ok(())
    }

    #[test]
    fn a_device_writing_meanwhile_is_never_overwritten() -> Result<(), Box<dyn std::error::Error>> {
        let (synced, requests, _) = exchange(
            "busy",
            vec![
                (OK, EMPTY),
                (CHANGED, ""),
                (OK, EMPTY),
                (CHANGED, ""),
                (OK, THEIRS),
                (CHANGED, ""),
            ],
        )?;
        assert_eq!(synced.err(), Some(SyncError::Server));
        assert_eq!(overwrites(&requests), 0);
        Ok(())
    }

    #[test]
    fn a_server_rejecting_its_own_tag_is_still_written() -> Result<(), Box<dyn std::error::Error>> {
        let (synced, requests, _) = exchange(
            "tag",
            vec![
                (OK, THEIRS),
                (CHANGED, ""),
                (OK, THEIRS),
                (CHANGED, ""),
                (OK, THEIRS),
                (OK, THEIRS),
                ("201 Created", ""),
                ("201 Created", ""),
            ],
        )?;
        assert!(synced.is_ok());
        // The budget, then its marker file
        assert_eq!(overwrites(&requests), 2);
        Ok(())
    }

    #[test]
    fn an_empty_local_copy_takes_the_server_one_on_opening() {
        let empty = AppData::new_empty().to_json();
        let restored = reconcile(Some(THEIRS), &empty, THEIRS, true);
        assert_eq!(restored.as_deref(), Some(THEIRS));
    }

    #[test]
    fn offline_edits_survive_a_first_sync_without_a_reference() {
        let merged = reconcile(None, LOCAL, THEIRS, true).unwrap_or_default();
        let data = AppData::from_json(&merged).unwrap_or_default();
        assert!(data.categories.contains(&"local".into()));
        assert!(data.categories.contains(&"theirs".into()));
    }

    #[test]
    fn read_errors_are_told_apart() {
        for (detail, kind) in [
            ("GET HTTP 401", SyncError::Refused),
            ("dropbox: HTTP 400 Bad Request", SyncError::Refused),
            ("GET HTTP 503", SyncError::Server),
            ("GET err: error sending request", SyncError::Unreachable),
        ] {
            assert_eq!(SyncError::from_read(detail), kind, "{detail}");
        }
    }
}
