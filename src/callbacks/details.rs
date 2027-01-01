// oxycash-rs - callbacks/details.rs
// Callbacks: line details, categories, reminder delay, profile password.
use slint::{ComponentHandle, Global, ModelRc, VecModel};

use crate::cloud::sync;
use crate::cloud::webdav::log_dav;
use crate::compute::{link_line_to_debt, sync_expenses_from_months};
use crate::i18n::tr;
use crate::model::{KIND_CREDIT_CARD, KIND_DEBT, Line, MONTHS, Section, parse_due, shift_due};
use crate::platform::notify;
use crate::push::{push_categories, push_debts, push_details, push_month};
use crate::security::applock;
use crate::security::crypt;
use crate::settings::{ProfileLock, save_config, save_lock};
use crate::state::{AppState, Shared, lock};
use crate::ui_helpers::show_toast;
use crate::{AppLock, AppWindow, Details};

const MAX_REMINDER_DAYS: i32 = 60;

/// Lock the screen if the profile has a password, otherwise announce right away.
pub fn start(window: &AppWindow, state: &AppState) {
    let locked = crypt::locked(&state.storage.cfg.active);
    AppLock::get(window).set_locked(locked);
    if state.storage.damaged.is_some() {
        show_lock(window, state);
    } else if !locked {
        opened(state);
    }
}

/// Show the lock screen while the active profile waits for its password.
pub fn show_lock(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let app_lock = AppLock::get(window);
    let damaged = state.storage.damaged.as_ref();
    let locked = crypt::locked(&cfg.active) || damaged.is_some();
    app_lock.set_newer(damaged.is_some_and(|path| crate::layout::made_by_newer(path)));
    app_lock.set_backup(
        state
            .storage
            .restorable()
            .map_or_else(String::new, |found| found.when)
            .into(),
    );
    app_lock.set_damaged(
        damaged
            .map_or_else(String::new, |path| path.display().to_string())
            .into(),
    );
    let names: Vec<slint::SharedString> = cfg
        .profiles
        .iter()
        .map(|p| p.name.as_str().into())
        .collect();
    let current = cfg.profiles.iter().position(|p| p.slug == cfg.active);
    app_lock.set_profiles(ModelRc::new(VecModel::from(names)));
    app_lock.set_current(current.and_then(|i| i32::try_from(i).ok()).unwrap_or(0));
    if !locked {
        app_lock.set_error("".into());
    }
    app_lock.set_locked(locked);
}

/// What needs the data to be readable.
fn opened(state: &AppState) {
    for (name, due) in crate::reminders::unreadable(&state.storage.data) {
        // The log is not encrypted: keep the names of the lines out of it
        let line = if crypt::enabled(&state.storage.cfg.active) {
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

/// Check the password of the active profile, then give access to its files, encrypting them
/// if it is not done yet.
fn open_data(st: &mut AppState, password: &str) -> Result<(), &'static str> {
    let slug = st.storage.cfg.active.clone();
    let Some(lock) = st.storage.cfg.locks.get(&slug) else {
        return Err("lock_wrong");
    };
    let key = if !lock.key.is_empty() {
        let Some(key) = crypt::unwrap_key(password, &lock.key) else {
            return Err("lock_wrong");
        };
        key
    } else if applock::verify(password, &lock.hash) {
        // A password set before the files were encrypted
        let Some((key, wrapped)) = new_key(password) else {
            return Err("t_error");
        };
        let lock = ProfileLock {
            hash: lock.hash.clone(),
            key: wrapped,
        };
        keep_lock(st, &slug, Some(lock)).ok_or("t_error")?;
        key
    } else {
        return Err("lock_wrong");
    };
    crypt::unlock(&slug, key);
    // Also finishes an encryption that was interrupted
    encrypt_files(st, &slug, &key);
    Ok(())
}

/// `None` when the config could not be written, which leaves the password as it was.
fn keep_lock(st: &mut AppState, slug: &str, lock: Option<ProfileLock>) -> Option<()> {
    save_lock(&mut st.storage.cfg, slug, lock)
        .map_err(|e| log_dav(&st.storage.cfg, &format!("password not saved: {e}")))
        .ok()
}

fn new_key(password: &str) -> Option<(crypt::Key, String)> {
    let key = crypt::new_key()?;
    Some((key, crypt::wrap(password, &key)?))
}

fn encrypt_files(st: &AppState, slug: &str, key: &crypt::Key) {
    if let Err(e) = st.storage.convert_files(slug, key, true) {
        log_dav(&st.storage.cfg, &format!("encrypt: {e}"));
    }
}

/// Set, change or remove the password of the active profile. `None` when the current one is
/// wrong or the files could not follow.
fn change_password(st: &mut AppState, current: &str, new: &str) -> Option<()> {
    let slug = st.storage.cfg.active.clone();
    if crypt::locked(&slug) {
        return None;
    }
    // Already open: the wrapped key only tells the key that is in use
    let old = st
        .storage
        .cfg
        .locks
        .get(&slug)
        .and_then(|lock| crypt::unwrap_key(current, &lock.key));
    if new.is_empty() {
        if let Some(key) = old
            && let Err(e) = st.storage.convert_files(&slug, &key, false)
        {
            log_dav(&st.storage.cfg, &format!("decrypt: {e}"));
            // The password stays, so do the encrypted files
            encrypt_files(st, &slug, &key);
            return None;
        }
        if keep_lock(st, &slug, None).is_none() {
            if let Some(key) = old {
                encrypt_files(st, &slug, &key);
            }
            return None;
        }
        crypt::forget(&slug);
        return Some(());
    }
    let key = match old {
        Some(key) => key,
        None => crypt::new_key()?,
    };
    let lock = ProfileLock {
        hash: applock::hash(new)?,
        key: crypt::wrap(new, &key)?,
    };
    // The key is saved before any file needs it
    keep_lock(st, &slug, Some(lock))?;
    crypt::unlock(&slug, key);
    encrypt_files(st, &slug, &key);
    Some(())
}

/// Run `apply` on the later occurrences of a recurring line, with their distance in months.
fn each_later(st: &mut AppState, si: i32, name: &str, mut apply: impl FnMut(&mut Line, i32)) {
    let source = MONTHS
        .iter()
        .position(|&m| m == st.current_month.as_str())
        .unwrap_or(0);
    for (index, key) in MONTHS.iter().enumerate().skip(source + 1) {
        let Some(month) = st.storage.data.months.get_mut(*key) else {
            continue;
        };
        for other in month.section_mut(Section::at(si)) {
            if other.name == name && other.recurring.is_some() {
                apply(other, (index - source) as i32);
            }
        }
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
    each_later(st, si, &name, |other, months| {
        other.due = shift_due(&due, months);
        other.category = category.to_string();
    });
}

/// Store the category of a line and hand it to its later occurrences.
fn set_category(st: &mut AppState, si: i32, li: i32, category: &str) {
    let Some(line) = st.line_mut(si, li) else {
        return;
    };
    line.category = category.to_string();
    if line.recurring.is_none() {
        return;
    }
    let name = line.name.clone();
    each_later(st, si, &name, |other, _| {
        other.category = category.to_string();
    });
}

pub fn register(window: &AppWindow, state: &Shared) {
    let details = Details::get(window);
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_save(move |si, key, due, doc, category| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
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
        details.on_set_line_category(move |si, key, category| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            let debt_category = st.storage.data.categories.iter().any(|c| {
                c.id == category.as_str() && (c.kind == KIND_DEBT || c.kind == KIND_CREDIT_CARD)
            });
            if !debt_category && let Some(line) = st.line_mut(si, li) {
                line.debt_id = None;
            }
            set_category(&mut st, si, li, &category);
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
            push_debts(&w, &st);
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_link_line_debt(move |si, key, debt_id, kind| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            let month = st.current_month.clone();
            let linked = link_line_to_debt(
                &mut st.storage.data,
                &month,
                Section::at(si),
                li.max(0) as usize,
                &debt_id,
                &kind,
            );
            if !linked {
                return;
            }
            st.collapse_lines(si.max(0) as usize);
            st.ensure_expanded();
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
            push_debts(&w, &st);
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_add_category(move |name| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            if !st.storage.data.add_category(&name) {
                return;
            }
            st.storage.save();
            push_details(&w, &st);
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_rename_category(move |id, name| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            if st.storage.data.rename_category(&id, &name) {
                st.storage.save();
            }
            push_details(&w, &st);
            push_month(&w, &st);
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_set_category_budget(move |id, text| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let text = text.trim();
            let budget = if text.is_empty() {
                Some(crate::money::Money::ZERO)
            } else {
                crate::money::parse(text)
            };
            let Some(budget) = budget else {
                return;
            };
            let mut st = lock(&state_ref);
            if st.storage.data.set_category_budget(&id, budget) {
                st.storage.save();
            }
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_cycle_line_vat(move |si, key| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(li) = st.line_pos(si, &key).map(|li| li as i32) else {
                return;
            };
            let Some(current) = st.line_mut(si, li).map(|l| l.vat.clone()) else {
                return;
            };
            let next = st.storage.data.cycle_line_vat(&current);
            if let Some(line) = st.line_mut(si, li) {
                line.vat = next.clone();
                if line.recurring.is_some() {
                    let name = line.name.clone();
                    each_later(&mut st, si, &name, |other, _| other.vat = next.clone());
                }
            }
            st.storage.save();
            push_month(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_cycle_category_vat(move |id| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            if st.storage.data.cycle_category_vat(&id) {
                st.storage.save();
            }
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_add_vat_rate(move |name, percent| {
            let (Some(w), Some(bp)) = (ww.upgrade(), crate::model::parse_percent(&percent)) else {
                return;
            };
            let mut st = lock(&state_ref);
            if st.storage.data.add_vat_rate(&name, bp) {
                st.storage.save();
            }
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_update_vat_rate(move |id, name, percent| {
            let (Some(w), Some(bp)) = (ww.upgrade(), crate::model::parse_percent(&percent)) else {
                return;
            };
            let mut st = lock(&state_ref);
            if st.storage.data.update_vat_rate(&id, &name, bp) {
                st.storage.save();
            }
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_delete_vat_rate(move |id| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.data.delete_vat_rate(&id);
            st.storage.save();
            push_categories(&w, &st);
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        details.on_delete_category(move |id| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.data.delete_category(&id);
            st.storage.save();
            push_details(&w, &st);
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
        // Leave a locked profile for another one
        let ww = window.as_weak();
        app_lock.on_choose(move |index| {
            if let Some(w) = ww.upgrade() {
                AppLock::get(&w).set_error("".into());
                w.invoke_switch_profile(index);
            }
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        app_lock.on_unlock(move |password| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let app_lock = AppLock::get(&w);
            if let Err(key) = open_data(&mut st, &password) {
                app_lock.set_error(tr(&st.storage.cfg.lang, key).into());
            } else {
                app_lock.set_error("".into());
                app_lock.set_locked(false);
                st.storage.load();
                opened(&st);
                crate::push::show_tutorial_if_due(&w, &st);
                drop(st);
                sync::refresh(&w, &state_ref, None);
            }
        });
    }
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        app_lock.on_restore(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            if !st.storage.restore_backup() {
                let lang = st.storage.cfg.lang.clone();
                show_toast(&w, &tr(&lang, "t_error"));
                return;
            }
            if st.storage.damaged.is_none() {
                opened(&st);
            }
            drop(st);
            sync::refresh(&w, &state_ref, None);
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
            let stored = st.storage.cfg.locks.get(&st.storage.cfg.active);
            if stored.is_some_and(|lock| !applock::verify(&current, &lock.hash)) {
                show_toast(&w, &tr(&lang, "lock_wrong"));
                return;
            }
            if change_password(&mut st, &current, &new).is_none() {
                show_toast(&w, &tr(&lang, "t_error"));
                return;
            }
            notify::refresh(&st.storage);
            push_details(&w, &st);
            show_toast(&w, &tr(&lang, "t_saved"));
        });
    }
}
