//! Daily payment reminder, at the hour chosen in the settings.

use crate::reminders::{self, Snapshot};
use crate::security::crypt;
use crate::settings::base_dir;
use crate::storage::Storage;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

#[cfg_attr(target_os = "android", path = "notify_android.rs")]
#[cfg_attr(target_os = "windows", path = "notify_windows.rs")]
#[cfg_attr(
    not(any(target_os = "android", target_os = "windows")),
    path = "notify_desktop.rs"
)]
mod platform;

#[cfg(target_os = "android")]
pub use platform::{init, request_permission};

/// The data directory and the snapshot the reminder is scheduled from.
static CURRENT: Mutex<Option<(PathBuf, Snapshot)>> = Mutex::new(None);

fn current() -> MutexGuard<'static, Option<(PathBuf, Snapshot)>> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner())
}

fn snapshot(storage: &Storage) -> Snapshot {
    let others = storage.other_years();
    let years: Vec<_> = std::iter::once(&storage.data).chain(&others).collect();
    Snapshot::new(&years, &storage.cfg)
}

/// Reschedule if the data or the settings changed. Locked data is left alone.
pub fn refresh(storage: &Storage) {
    if crypt::locked(&storage.cfg.active) || storage.damaged.is_some() {
        return;
    }
    let dir = base_dir(&storage.cfg);
    let next = (dir, snapshot(storage));
    let mut current = current();
    if current.as_ref() != Some(&next) {
        platform::schedule(&next.0, &next.1);
        *current = Some(next);
    }
}

/// A changed hour or delay may make today's reminder due again.
pub fn settings_changed(storage: &Storage) {
    reminders::clear_done(&base_dir(&storage.cfg));
    refresh(storage);
}

pub fn test(storage: &Storage) {
    let snapshot = snapshot(storage);
    let today = jiff::ZonedDateTime::now().date();
    platform::show(&snapshot.test_message(today), None);
}

/// Show today's reminder if its hour has passed while nothing else did it.
/// On Android the scheduled job takes care of it.
pub fn catch_up() {
    if cfg!(target_os = "android") {
        return;
    }
    let current = current();
    let Some((dir, snapshot)) = current.as_ref() else {
        return;
    };
    let now = jiff::ZonedDateTime::now();
    let today = now.date();
    let early = u32::try_from(now.hour()).is_ok_and(|h| h < snapshot.hour);
    if !snapshot.enabled || early || reminders::is_done(dir, today) {
        return;
    }
    if let Some(message) = snapshot.message(today) {
        platform::show(&message, Some(&today.to_string()));
        reminders::mark_done(dir, today);
    }
}

/// Check every minute while the app runs. Keep the timer alive.
pub fn watch() -> slint::Timer {
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_secs(60),
        catch_up,
    );
    timer
}
