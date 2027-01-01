use crate::cloud::remote::{Target, target_id};
use crate::layout::{base_file, forget_seen, move_file, sync_root};
use crate::security::crypt;
use crate::settings::Config;
use crate::settings::Service;
use crate::settings::log_dav;
use crate::years;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

pub fn target_key(cfg: &Config, slug: &str) -> Option<u64> {
    let mut hasher = DefaultHasher::new();
    cfg.targets(slug).first()?.key().hash(&mut hasher);
    Some(hasher.finish())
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
