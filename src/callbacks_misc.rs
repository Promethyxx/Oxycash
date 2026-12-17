// oxycash-rs - callbacks_misc.rs
// Callbacks: manual save, go-to-config shortcut, on_close backup.
use slint::{ComponentHandle, Weak};
use std::cell::Cell;
use std::sync::{Arc, Mutex};

use crate::i18n::tr;
use crate::state::{AppState, lock};
use crate::ui_helpers::{show_toast, status_str};
use crate::{AppWindow, Tab};

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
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
            show_toast(&w, &tr(&st.storage.cfg.lang, "t_saved"));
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
            crate::window_state::save(w.window());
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
        crate::sync::flush();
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
