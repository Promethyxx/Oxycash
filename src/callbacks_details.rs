// oxycash-rs - callbacks_details.rs
// Callbacks: line details, categories, reminder delay, master password.
use slint::{ComponentHandle, Global};

use crate::applock;
use crate::config::save_config;
use crate::i18n::tr;
use crate::model::{MONTHS, parse_due, shift_due};
use crate::push::{push_details, push_month};
use crate::state::{AppState, Shared, lock};
use crate::ui_helpers::show_toast;
use crate::webdav::log_dav;
use crate::{AppLock, AppWindow, Details};

const MAX_REMINDER_DAYS: i32 = 60;

/// Lock the screen if a master password is set, otherwise announce right away.
pub fn start(window: &AppWindow, state: &AppState) {
    for (name, due) in crate::reminders::unreadable(&state.storage.data) {
        log_dav(
            &state.storage.cfg,
            &format!("reminders: unreadable due date '{due}' on '{name}'"),
        );
    }
    let locked = !state.storage.cfg.master_hash.is_empty();
    AppLock::get(window).set_locked(locked);
    if !locked {
        announce(state);
    }
}

#[cfg(not(target_os = "android"))]
fn announce(state: &AppState) {
    let cfg = &state.storage.cfg;
    let found = crate::reminders::due_soon(
        &state.storage.data,
        jiff::ZonedDateTime::now().date(),
        cfg.reminder_days,
    );
    crate::reminders::notify(tr(&cfg.lang, "rem_title"), &found, &cfg.currency);
}

#[cfg(target_os = "android")]
fn announce(_state: &AppState) {}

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
            push_details(&w, &st);
        });
    }

    let app_lock = AppLock::get(window);
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        app_lock.on_unlock(move |password| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let st = lock(&state_ref);
            let app_lock = AppLock::get(&w);
            if applock::verify(&password, &st.storage.cfg.master_hash) {
                app_lock.set_error("".into());
                app_lock.set_locked(false);
                announce(&st);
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
            let hash = if new.is_empty() {
                String::new()
            } else {
                match applock::hash(&new) {
                    Some(hash) => hash,
                    None => {
                        show_toast(&w, &tr(&lang, "t_error"));
                        return;
                    }
                }
            };
            st.storage.cfg.master_hash = hash;
            save_config(&st.storage.cfg);
            push_details(&w, &st);
            show_toast(&w, &tr(&lang, "t_saved"));
        });
    }
}
