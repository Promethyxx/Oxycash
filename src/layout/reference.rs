//! Where what synchronisation keeps of a profile is on the disk.
use std::path::{Path, PathBuf};

use super::profile_dir;
use crate::settings::{Config, base_dir, log_dav};
use crate::years;

pub const BASE_FILE: &str = "last_sync.json";

pub const SYNC_FOLDER: &str = "sync";

/// Name of the files holding what was last read from a server, before the server's mark.
pub const SEEN_FILE: &str = "seen_";

/// Where the sync files of a profile are kept, apart from its data.
pub fn sync_root(cfg: &Config, slug: &str) -> PathBuf {
    base_dir(cfg).join(SYNC_FOLDER).join(slug)
}

pub fn sync_dir(cfg: &Config, doc: &str) -> PathBuf {
    let (slug, year) = years::split_doc(doc);
    sync_root(cfg, slug).join(year.to_string())
}

pub fn base_file(cfg: &Config, doc: &str) -> PathBuf {
    sync_dir(cfg, doc).join(BASE_FILE)
}

/// Move the reference copy that earlier versions kept elsewhere, and drop what
/// they kept of the servers inside the profile.
pub fn adopt_base(cfg: &Config, doc: &str) {
    let new = base_file(cfg, doc);
    let (slug, year) = years::split_doc(doc);
    let in_profile = profile_dir(cfg, slug)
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

pub fn move_file(cfg: &Config, from: &Path, to: &Path) {
    let moved = to
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::rename(from, to));
    if let Err(e) = moved {
        log_dav(cfg, &format!("sync: move reference copy failed: {e}"));
    }
}

/// Remove what was kept of the servers next to a reference copy.
pub fn forget_seen(base: &Path) {
    let Some(entries) = base.parent().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(SEEN_FILE) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
