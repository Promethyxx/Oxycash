// Show what the background exchanges bring back.
use std::sync::{Arc, Mutex};

use slint::ComponentHandle;

use crate::AppWindow;
use crate::callbacks::details::show_lock;
use crate::i18n::tr;
use crate::push::{push_conflicts, push_data, push_settings, push_status};
use crate::shared::SyncError;
use crate::state::{AppState, lock};
use crate::storage::ProfileChange;
use crate::sync::{self, Remote};
use crate::ui_helpers::show_toast;

type Done = Box<dyn FnOnce(&AppWindow, bool) + Send>;

/// Show what a background exchange brought back.
pub fn watch(w: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let weak = w.as_weak();
    let state = state.clone();
    sync::listen(move |synced| {
        let weak = weak.clone();
        let state = state.clone();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = lock(&state);
            if st.storage.syncing {
                return;
            }
            st.storage.dav_ok = synced.is_ok();
            report(&w, &mut st, synced.as_ref().err().copied(), false);
            if synced.is_ok_and(|s| st.storage.apply_synced(&s)) {
                push_data(&w, &mut st);
            }
            push_conflicts(&w, &st);
            push_status(&w, &st);
        });
    });
}

/// Explain a failure once, until it changes or goes away.
fn report(w: &AppWindow, st: &mut AppState, error: Option<SyncError>, again: bool) {
    if !again && st.storage.sync_error == error {
        return;
    }
    st.storage.sync_error = error;
    let message = error.map_or_else(String::new, |e| tr(&st.storage.cfg.lang, e.key()));
    if !message.is_empty() {
        show_toast(w, &message);
    }
    w.set_settings_dav_status(message.into());
}

/// Show the local copy right away, then replace it with the server version when it arrives.
/// The content stays read-only in between.
pub fn refresh(w: &AppWindow, state: &Arc<Mutex<AppState>>, done: Option<Done>) {
    let mut st = lock(state);
    show_lock(w, &st);
    push_data(w, &mut st);
    push_settings(w, &st);
    w.set_profile_name(st.storage.active_profile().name.clone().into());
    push_status(w, &st);

    if !st.storage.syncing {
        return;
    }

    let seq = st.storage.load_seq;
    let weak = w.as_weak();
    let state = state.clone();
    sync::queue_load(
        st.storage.cfg.clone(),
        st.storage.cfg.active.clone(),
        st.storage.local_documents(),
        move |profiles, remote| {
            let _ = slint::invoke_from_event_loop(move || {
                let Some(w) = weak.upgrade() else { return };
                let mut st = lock(&state);
                match profiles.map_or(ProfileChange::None, |p| st.storage.apply_profiles(&p)) {
                    ProfileChange::Active => {
                        st.storage.load();
                        drop(st);
                        refresh(&w, &state, done);
                        return;
                    }
                    ProfileChange::List => {
                        push_settings(&w, &st);
                        w.set_profile_name(st.storage.active_profile().name.clone().into());
                    }
                    ProfileChange::None => {}
                }
                if st.storage.load_seq != seq {
                    return;
                }
                let error = match &remote {
                    Remote::Failed(e) => Some(*e),
                    _ => None,
                };
                let ok = st.storage.apply_remote(remote);
                // `done` is set when the user asked, who then gets the answer again
                report(&w, &mut st, error, done.is_some());
                push_data(&w, &mut st);
                push_status(&w, &st);
                if let Some(done) = done {
                    done(&w, ok);
                }
            });
        },
    );
}
