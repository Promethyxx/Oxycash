// oxycash-rs - callbacks_details.rs
// Callbacks: line details, categories, reminder delay, master password.
use slint::{ComponentHandle, Global};

use crate::applock;
use crate::config::save_config;
use crate::crypt;
use crate::i18n::tr;
use crate::model::{MONTHS, parse_due, shift_due};
use crate::notify;
use crate::push::{push_categories, push_details, push_month};
use crate::state::{AppState, Shared, lock};
use crate::sync;
use crate::ui_helpers::show_toast;
use crate::webdav::log_dav;
use crate::{AppLock, AppWindow, Details};

const MAX_REMINDER_DAYS: i32 = 60;

/// Lock the screen if a master password is set, otherwise announce right away.
pub fn start(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let locked = !cfg.master_hash.is_empty() || !cfg.master_key.is_empty();
    AppLock::get(window).set_locked(locked);
    if !locked {
        opened(state);
    }
}

/// What needs the data to be readable.
fn opened(state: &AppState) {
    for (name, due) in crate::reminders::unreadable(&state.storage.data) {
        // The log is not encrypted: keep the names of the lines out of it
        let line = if crypt::enabled() {
            String::new()
        } else {
            format!(" on '{name}'")
        };
        log_dav(
            &state.storage.cfg,
            &format!("reminders: unreadable due date '{due}'{line}"),
        );
    }
    notify::refresh(&state.storage);
    notify::catch_up();
}

/// Check the password, then give access to the files, encrypting them if it is not done yet.
fn open_data(st: &mut AppState, password: &str) -> bool {
    let cfg = &st.storage.cfg;
    if !cfg.master_key.is_empty() {
        let Some(key) = crypt::unwrap_key(password, &cfg.master_key) else {
            return false;
        };
        crypt::set_key(Some(key));
        // Finishes an encryption that was interrupted
        encrypt_files(st, &key);
    } else if applock::verify(password, &cfg.master_hash) {
        // A password set before the files were encrypted
        if let Some((key, wrapped)) = new_key(password) {
            st.storage.cfg.master_key = wrapped;
            save_config(&st.storage.cfg);
            crypt::set_key(Some(key));
            encrypt_files(st, &key);
        }
    } else {
        return false;
    }
    true
}

fn new_key(password: &str) -> Option<(crypt::Key, String)> {
    let key = crypt::new_key()?;
    Some((key, crypt::wrap(password, &key)?))
}

fn encrypt_files(st: &AppState, key: &crypt::Key) {
    if let Err(e) = st.storage.convert_files(key, true) {
        log_dav(&st.storage.cfg, &format!("encrypt: {e}"));
    }
}

/// Set, change or remove the password. `None` when the files could not follow.
fn change_password(st: &mut AppState, current: &str, new: &str) -> Option<()> {
    // Already open: the wrapped key only tells the key that is in use
    let old = crypt::unwrap_key(current, &st.storage.cfg.master_key);
    if new.is_empty() {
        if let Some(key) = old {
            st.storage.convert_files(&key, false).ok()?;
            // The key is about to be forgotten: the encrypted remote copies must go back to plain text
            sync::queue_decrypt(st.storage.cfg.clone(), key);
        }
        st.storage.cfg.master_hash.clear();
        st.storage.cfg.master_key.clear();
        save_config(&st.storage.cfg);
        crypt::set_key(None);
        return Some(());
    }
    let key = match old {
        Some(key) => key,
        None => crypt::new_key()?,
    };
    let hash = applock::hash(new)?;
    st.storage.cfg.master_key = crypt::wrap(new, &key)?;
    st.storage.cfg.master_hash = hash;
    // The key is saved before any file needs it
    save_config(&st.storage.cfg);
    crypt::set_key(Some(key));
    encrypt_files(st, &key);
    Some(())
}

fn section_key(si: i32) -> &'static str {
    match si {
        0 => "income",
        1 => "withdrawals",
        2 => "fixed",
        _ => "variables",
    }
}

/// Store the details of a line and hand the due day and category to its later occurrences.
fn set_details(st: &mut AppState, si: i32, li: i32, due: String, doc: &str, category: &str) {
    let Some(line) = st.line_mut(si, li) else {
        return;
    };
    line.due = due.clone();
    line.doc_number = doc.trim().to_string();
    line.category = category.to_string();
    if line.recurring.is_none() {
        return;
    }
    let name = line.name.clone();
    let source = MONTHS
        .iter()
        .position(|&m| m == st.current_month.as_str())
        .unwrap_or(0);
    for (index, key) in MONTHS.iter().enumerate().skip(source + 1) {
        let Some(month) = st.storage.data.months.get_mut(*key) else {
            continue;
        };
        for other in month.section_mut(section_key(si)) {
            if other.name == name && other.recurring.is_some() {
                other.due = shift_due(&due, (index - source) as i32);
                other.category = category.to_string();
            }
        }
    }
}

pub fn register(window: &AppWindow, state: &Shared) {
    let details = Details::get(window);
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_save(move |si, li, due, doc, category| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let lang = st.storage.cfg.lang.clone();
            let Some(due) = parse_due(&due) else {
                show_toast(&w, &tr(&lang, "t_bad_date"));
                return;
            };
            set_details(&mut st, si, li, due, &doc, &category);
            st.storage.save();
            push_month(&w, &st);
            show_toast(&w, &tr(&lang, "t_saved"));
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_add_category(move |name| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let name = name.trim().to_string();
            let mut st = lock(&state_ref);
            let categories = &mut st.storage.data.categories;
            if name.is_empty() || categories.contains(&name) {
                return;
            }
            categories.push(name);
            categories.sort_by_key(|c| c.to_lowercase());
            st.storage.save();
            push_details(&w, &st);
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_delete_category(move |name| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let data = &mut st.storage.data;
            data.categories.retain(|c| c != name.as_str());
            for month in data.months.values_mut() {
                for lines in [
                    &mut month.income,
                    &mut month.withdrawals,
                    &mut month.fixed,
                    &mut month.variables,
                ] {
                    for line in lines.iter_mut().filter(|l| l.category == name.as_str()) {
                        line.category.clear();
                    }
                }
            }
            st.storage.save();
            push_month(&w, &st);
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_set_reminder_days(move |days| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.cfg.reminder_days = days.clamp(0, MAX_REMINDER_DAYS) as u32;
            save_config(&st.storage.cfg);
            notify::settings_changed(&st.storage);
            push_details(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_set_reminder_hour(move |hour| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.cfg.reminder_hour = hour.rem_euclid(24) as u32;
            save_config(&st.storage.cfg);
            notify::settings_changed(&st.storage);
            push_details(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_set_notify_enabled(move |enabled| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.cfg.notify_enabled = enabled;
            save_config(&st.storage.cfg);
            #[cfg(target_os = "android")]
            if enabled {
                notify::request_permission();
            }
            notify::settings_changed(&st.storage);
            push_details(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        details.on_test_reminder(move || notify::test(&lock(&state_ref).storage));
    }

    let app_lock = AppLock::get(window);
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        app_lock.on_unlock(move |password| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let app_lock = AppLock::get(&w);
            if open_data(&mut st, &password) {
                app_lock.set_error("".into());
                app_lock.set_locked(false);
                st.storage.load();
                opened(&st);
                drop(st);
                sync::refresh(&w, &state_ref, None);
            } else {
                app_lock.set_error(tr(&st.storage.cfg.lang, "lock_wrong").into());
            }
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        app_lock.on_set_password(move |current, new| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let lang = st.storage.cfg.lang.clone();
            let stored = &st.storage.cfg.master_hash;
            if !stored.is_empty() && !applock::verify(&current, stored) {
                show_toast(&w, &tr(&lang, "lock_wrong"));
                return;
            }
            if change_password(&mut st, &current, &new).is_none() {
                show_toast(&w, &tr(&lang, "t_error"));
                return;
            }
            push_details(&w, &st);
            show_toast(&w, &tr(&lang, "t_saved"));
        });
    }
}
