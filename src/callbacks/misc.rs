// oxycash-rs - callbacks/misc.rs
// Callbacks: manual save, go-to-config shortcut, on_close backup.
use slint::{ComponentHandle, Global, Weak};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

use crate::cloud::sync::push_data;
use crate::i18n::tr;
use crate::push::push_settings;
use crate::state::{AppState, lock};
use crate::storage::{SyncStatus, on_write_failure};
use crate::ui_helpers::{show_toast, status_str};
use crate::{AppWindow, Tab, Tools};

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    // A change that could not be written is announced once the current action is over
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        on_write_failure(move || {
            let state_ref = state_ref.clone();
            let _ = ww.upgrade_in_event_loop(move |w| {
                let lang = lock(&state_ref).storage.cfg.lang.clone();
                w.set_sync_status(status_str(SyncStatus::SaveFailed).into());
                show_toast(&w, &tr(&lang, "t_save_failed"));
            });
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        Tools::get(window).on_undo(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            if st.storage.syncing {
                return;
            }
            let key = if st.storage.undo() {
                push_data(&w, &mut st);
                push_settings(&w, &st);
                "t_undone"
            } else {
                "t_nothing"
            };
            show_toast(&w, &tr(&st.storage.cfg.lang, key));
        });
    }

    // Manual save
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_save_requested(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let status = st.storage.save();
            w.set_sync_status(status_str(status).into());
            if status != SyncStatus::SaveFailed {
                show_toast(&w, &tr(&st.storage.cfg.lang, "t_saved"));
            }
        });
    }

    // Navigate to config tab
    {
        let ww = window.as_weak();
        window.on_go_config(move || {
            if let Some(w) = ww.upgrade() {
                w.set_current_tab(Tab::Config);
            }
        });
    }

    // Synchronise and back up before closing
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        let closing = Cell::new(false);
        window.window().on_close_requested(move || {
            let Some(w) = ww.upgrade() else {
                return slint::CloseRequestResponse::HideWindow;
            };
            // Closing a second time does not wait for the server
            if closing.replace(true) {
                return slint::CloseRequestResponse::HideWindow;
            }
            #[cfg(not(target_os = "android"))]
            crate::platform::window_state::save(w.window());
            show_closing(&w);
            close_when_done(w.as_weak(), state_ref.clone());
            slint::CloseRequestResponse::KeepWindowShown
        });
    }
}

fn show_closing(w: &AppWindow) {
    w.set_syncing(true);
    w.set_sync_status("syncing".into());
}

fn close_when_done(weak: Weak<AppWindow>, state: Arc<Mutex<AppState>>) {
    std::thread::spawn(move || {
        crate::cloud::sync::flush();
        // Queued after what the flush brought back, which is then part of the backup
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            show_closing(&w);
            let backup = lock(&state).storage.exit_backup();
            std::thread::spawn(move || {
                backup();
                let _ = weak.upgrade_in_event_loop(|w| {
                    if let Err(e) = w.hide() {
                        eprintln!("close: {e}");
                    }
                });
            });
        });
    });
}
