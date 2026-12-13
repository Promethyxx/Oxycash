// oxycash-rs - shared.rs
// One synchronisation of a profile: read the server, merge, write back.
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::Mutex;

use reqwest::blocking::Client;
use serde_json::Value;

use crate::config::{Config, base_dir};
use crate::merge::merge;
use crate::model::AppData;
use crate::profiles::is_empty_data;
use crate::remote::{Expect, Target, Written};
use crate::webdav::log_dav;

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
    let text = std::fs::read_to_string(base_file(cfg, slug)).ok()?;
    let (key, json) = text.split_once('\n')?;
    (key.parse() == Ok(target)).then(|| json.to_string())
}

pub fn write_base(cfg: &Config, slug: &str, target: u64, json: &str) {
    if let Err(e) = std::fs::write(base_file(cfg, slug), format!("{target}\n{json}")) {
        log_dav(cfg, &format!("sync: keep reference copy failed: {e}"));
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
    if loading && (base.is_none() || is_empty_data(local)) {
        return value(remote).map(|_| remote.to_string());
    }
    combine(base.unwrap_or_default(), local, remote)
}

fn mirror(client: &Client, cfg: &Config, mirrors: &[Target], json: &str, ts: u64) {
    for target in mirrors {
        if target.write(client, json, &Expect::Any, cfg) == Written::Done {
            target.write_marker(client, ts, cfg);
            if cfg.backup_webdav {
                target.backup(client, json, cfg);
            }
        }
    }
}

/// `None` when the main server cannot be read or written.
/// `loading` is the first exchange after opening a profile.
pub fn sync_data(
    client: &Client,
    cfg: &Config,
    slug: &str,
    local: &str,
    loading: bool,
    ts: u64,
) -> Option<Synced> {
    let targets = cfg.targets(slug);
    let (primary, mirrors) = targets.split_first()?;
    let key = target_key(cfg, slug)?;
    let base = read_base(cfg, slug, key);
    let done = |merged: String| {
        Some(Synced {
            slug: slug.to_string(),
            target: key,
            sent: local.to_string(),
            merged,
        })
    };

    for attempt in 0..3 {
        let found = match primary.read(client) {
            Ok(found) => found,
            Err(e) => {
                log_once(cfg, &format!("sync: {e}"));
                if !loading {
                    mirror(client, cfg, mirrors, local, ts);
                }
                return None;
            }
        };
        let (merged, expect) = match found {
            None if is_empty_data(local) && base.is_none() => return done(local.to_string()),
            None => (local.to_string(), Expect::Absent),
            Some((remote, version)) => {
                let Some(merged) = reconcile(base.as_deref(), local, &remote, loading) else {
                    log_once(cfg, "sync: unreadable server copy, left untouched");
                    return None;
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
        // Some servers never accept their own version tag
        let expect = if attempt == 2 { Expect::Any } else { expect };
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
            Written::Conflict => continue,
            Written::Failed => return None,
        }
    }
    None
}
