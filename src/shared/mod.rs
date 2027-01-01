// oxycash-rs - shared.rs
// One synchronisation of a profile: read the server, merge, write back.
use crate::error::Error;
use std::collections::BTreeSet;
use std::sync::Mutex;

use reqwest::blocking::Client;
use serde_json::Value;

use crate::cloud::merge::{Conflict, merge, patch, split};
use crate::cloud::remote::{Tags, Target, Written};
use crate::model::AppData;
use crate::profiles::is_empty_data;
use crate::settings::Config;
use crate::settings::log_dav;
use crate::years;

mod base;
pub use crate::layout::sync_root;
#[cfg(test)]
pub use crate::layout::{BASE_FILE, sync_dir};
pub use base::{forget_base, last_success, move_base, target_key, write_base};
use base::{note_success, read_base};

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
mod tests;
