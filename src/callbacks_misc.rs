// oxycash-rs - callbacks_misc.rs
// Callbacks: manual save, go-to-config shortcut, on_close backup.
use slint::ComponentHandle;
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

    // Backup on window close
    {
        let state_ref = state.clone();
        #[cfg(not(target_os = "android"))]
        let ww = window.as_weak();
        window.window().on_close_requested(move || {
            #[cfg(not(target_os = "android"))]
            if let Some(w) = ww.upgrade() {
                crate::window_state::save(w.window());
            }
            crate::sync::flush();
            let st = lock(&state_ref);
            st.storage.backup_on_exit();
            slint::CloseRequestResponse::HideWindow
        });
    }
}
