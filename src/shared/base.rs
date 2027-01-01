use crate::cloud::drive::Service;
use crate::cloud::remote::{SEEN_FILE, Target};
use crate::cloud::webdav::log_dav;
use crate::security::crypt;
use crate::settings::{Config, base_dir};
use crate::{layout, years};
use sha2::{Digest, Sha256};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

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
        Target::Cloud {
            service, folder, ..
        } => format!("{} {folder}", service.name()),
    };
    let digest = Sha256::digest(name.as_bytes());
    digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Whether a reference copy kept by 3.9.0 or earlier belongs to `target`. OneDrive replaces
/// its token, so the old mark cannot be recomputed for it.
pub(super) fn legacy_base(target: &Target, mark: &str) -> bool {
    let mut hasher = DefaultHasher::new();
    target.key().hash(&mut hasher);
    mark.parse::<u64>().is_ok_and(|mark| {
        mark == hasher.finish()
            || matches!(
                target,
                Target::Cloud {
                    service: Service::OneDrive,
                    ..
                }
            )
    })
}

pub(super) const SUCCESS_FILE: &str = "last_success";

pub(super) fn note_success(cfg: &Config, slug: &str, ts: u64) {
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

pub(super) fn base_file(cfg: &Config, doc: &str) -> PathBuf {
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

pub(super) fn move_file(cfg: &Config, from: &Path, to: &Path) {
    let moved = to
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::rename(from, to));
    if let Err(e) = moved {
        log_dav(cfg, &format!("sync: move reference copy failed: {e}"));
    }
}

/// Folders only go once empty.
pub(super) fn prune(path: &Path) {
    for dir in path.ancestors().skip(1).take(2) {
        let _ = std::fs::remove_dir(dir);
    }
}

pub(super) fn read_base(cfg: &Config, slug: &str) -> Option<String> {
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
pub(super) fn forget_seen(base: &Path) {
    let Some(entries) = base.parent().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().starts_with(SEEN_FILE) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
