// oxycash-rs - callbacks_details.rs
// Callbacks: line details, categories, reminder delay, master password.
use slint::{ComponentHandle, Global};

use crate::applock;
use crate::compute::{link_line_to_debt, sync_expenses_from_months};
use crate::config::save_config;
use crate::crypt;
use crate::i18n::tr;
use crate::model::{KIND_CREDIT_CARD, KIND_DEBT, Line, MONTHS, Section, parse_due, shift_due};
use crate::notify;
use crate::push::{push_categories, push_debts, push_details, push_month};
use crate::state::{AppState, Shared, lock};
use crate::sync;
use crate::ui_helpers::show_toast;
use crate::webdav::log_dav;
use crate::{AppLock, AppWindow, Details};

const MAX_REMINDER_DAYS: i32 = 60;

/// Lock the screen if a master password is set, otherwise announce right away.
pub fn start(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let locked = cfg.has_password();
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
        let Some((key, wrapped)) = new_key(password) else {
            return false;
        };
        st.storage.cfg.master_key = wrapped;
        save_config(&st.storage.cfg);
        crypt::set_key(Some(key));
        encrypt_files(st, &key);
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
        if let Some(key) = old
            && let Err(e) = st.storage.convert_files(&key, false)
        {
            log_dav(&st.storage.cfg, &format!("decrypt: {e}"));
            // The password stays, so do the encrypted files
            encrypt_files(st, &key);
            return None;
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
        details.on_set_line_category(move |si, li, category| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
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
        details.on_link_line_debt(move |si, li, debt_id, kind| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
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
        details.on_cycle_line_vat(move |si, li| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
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
