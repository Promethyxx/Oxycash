// oxycash-rs - settings/backup.rs
use std::path::PathBuf;

use super::{Config, backup_dir};
use crate::security::crypt;

pub(super) fn ts_filename() -> String {
    jiff::ZonedDateTime::now()
        .strftime("%Y-%m-%d_%H%M%S")
        .to_string()
}

const BACKUPS_KEPT: usize = 30;

fn is_backup_of(name: &str, doc: &str) -> bool {
    name.strip_prefix("oxycash_")
        .and_then(|rest| rest.strip_prefix(doc))
        .and_then(|rest| rest.strip_prefix('_'))
        .and_then(|rest| rest.strip_suffix(".json"))
        .is_some_and(|stamp| {
            stamp.len() == 17
                && stamp.bytes().enumerate().all(|(i, b)| match i {
                    4 | 7 => b == b'-',
                    10 => b == b'_',
                    _ => b.is_ascii_digit(),
                })
        })
}

pub fn excess_backups(mut names: Vec<String>, doc: &str) -> Vec<String> {
    names.retain(|name| is_backup_of(name, doc));
    names.sort();
    names.truncate(names.len().saturating_sub(BACKUPS_KEPT));
    names
}

fn prune_backups(cfg: &Config, dir: &std::path::Path, doc: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let names = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    for name in excess_backups(names, doc) {
        if let Err(e) = std::fs::remove_file(dir.join(&name)) {
            crate::cloud::webdav::log_dav(cfg, &format!("backup {name} not removed: {e}"));
        }
    }
}

/// The local backups of a document, newest first, each with the time it was made.
pub fn local_backups(cfg: &Config, doc: &str) -> Vec<(PathBuf, String)> {
    let Ok(entries) = std::fs::read_dir(backup_dir(cfg)) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().into_string().ok()?;
            if !is_backup_of(&name, doc) {
                return None;
            }
            let stamp = name.strip_suffix(".json")?;
            let stamp = stamp.get(stamp.len() - 17..)?;
            let (day, time) = stamp.split_once('_')?;
            let when = format!("{day} {}:{}", time.get(..2)?, time.get(2..4)?);
            Some((backup_dir(cfg).join(name), when))
        })
        .collect();
    found.sort();
    found.reverse();
    found
}

pub fn backup_local(cfg: &Config, slug: &str, json: &str) {
    if !cfg.backup_local {
        return;
    }
    let dir = backup_dir(cfg);
    let _ = std::fs::create_dir_all(&dir);
    let fname = format!("oxycash_{}_{}.json", slug, ts_filename());
    let profile = crate::years::split_doc(slug).0;
    if let Err(e) = crypt::write(profile, &dir.join(&fname), json) {
        crate::cloud::webdav::log_dav(cfg, &format!("backup {fname} failed: {e}"));
    }
    prune_backups(cfg, &dir, slug);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_thirty_newest_backups_of_a_document_are_kept() {
        let name = |doc: &str, day: u32| format!("oxycash_{doc}_2026-01-{day:02}_120000.json");
        let mut names: Vec<String> = (1..=31).rev().map(|day| name("peter", day)).collect();
        names.push(name("peter-2027", 1));
        names.push(name("peter_x", 1));
        names.push("oxycash_peter_v1.json".into());
        assert_eq!(excess_backups(names, "peter"), [name("peter", 1)]);
    }
}
