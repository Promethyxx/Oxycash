use super::*;
use crate::callbacks::sync::refresh;
use crate::security::crypt;

pub(super) fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    // ── Profiles ──────────────────────────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_switch_profile(move |idx| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let i = idx as usize;
            if i < st.storage.cfg.profiles.len() {
                let slug = st.storage.cfg.profiles[i].slug.clone();
                st.storage.switch_profile(&slug);
                crate::push::show_tutorial_if_due(&w, &st);
                drop(st);
                refresh(&w, &state_ref, None);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_mode(move |code| {
            let (Some(w), Some(mode)) = (ww.upgrade(), Mode::from_code(&code)) else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.data.mode = Some(mode);
            st.storage
                .data
                .tabs
                .get_or_insert_with(Default::default)
                .apply_mode(mode);
            st.storage.save();
            push_settings(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        window.on_tutorial_closed(move |hide| {
            let mut st = lock(&state_ref);
            st.storage.data.tutorial = Some(!hide);
            st.storage.save();
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_profile(move |idx| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let i = idx as usize;
            if i < st.storage.cfg.profiles.len() && st.storage.cfg.profiles.len() > 1 {
                let slug = st.storage.cfg.profiles[i].slug.clone();
                if crypt::locked(&slug) {
                    show_toast(&w, &tr(&st.storage.cfg.lang, "t_profile_locked"));
                    return;
                }
                if crypt::enabled(&slug) {
                    show_toast(&w, &tr(&st.storage.cfg.lang, "t_profile_unprotect"));
                    return;
                }
                if !st.storage.delete_profile(&slug) {
                    show_toast(&w, &tr(&st.storage.cfg.lang, "t_error"));
                    return;
                }
                st.storage.load();
                drop(st);
                refresh(&w, &state_ref, None);
                show_toast(&w, &tr(&lang_of(&state_ref), "t_profile_deleted"));
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_profile(move |name, mode| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let n: String = name.into();
            let n = n.trim();
            if n.is_empty() {
                return;
            }
            let slug = st.storage.add_profile(n);
            st.storage.switch_profile(&slug);
            let mode = Mode::from_code(&mode).unwrap_or_default();
            st.storage.data.mode = Some(mode);
            st.storage
                .data
                .tabs
                .get_or_insert_with(Default::default)
                .apply_mode(mode);
            st.storage.save();
            drop(st);
            refresh(&w, &state_ref, None);
            show_toast(
                &w,
                &format!("{} : {}", tr(&lang_of(&state_ref), "t_profile_created"), n),
            );
        });
    }

    // Rename profile
    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_rename_profile(move |new_name| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let n: String = new_name.into();
            let old_slug = st.storage.cfg.active.clone();
            let _new_slug = st.storage.rename_profile(&old_slug, &n);
            // If slug changed, update active month key prefix is unaffected
            // (month keys are JAN/FEB/... not slug-based)
            st.storage.load();
            let renamed = st.storage.active_profile().name == n.trim();
            drop(st);
            refresh(&w, &state_ref, None);
            let lang = lang_of(&state_ref);
            if renamed {
                show_toast(&w, &format!("{} : {}", tr(&lang, "t_profile_renamed"), n));
            } else {
                show_toast(&w, &tr(&lang, "t_sync_busy"));
            }
        });
    }
}
