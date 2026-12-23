use super::*;

pub(super) fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    // ── Currency / Lang / Theme / Font ────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_save_month_start(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage
                .set_month_start(&w.get_settings_month_start_edit());
            let day = st.storage.cfg.month_start;
            st.current_month = detect_budget_month(day).to_string();
            w.set_settings_month_start_edit(day.to_string().into());
            let year = crate::years::current(day);
            if year == st.storage.cfg.year {
                push_month(&w, &st);
                push_charts(&w, &st);
            } else {
                st.storage.switch_year(year);
                drop(st);
                sync::refresh(&w, &state_ref, None);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_save_currency(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let cur: String = w.get_settings_currency_edit().into();
            st.storage.set_currency(&cur);
            w.set_currency(st.storage.cfg.currency.clone().into());
            push_currencies(&w, &st);
            show_toast(&w, &tr(&st.storage.cfg.lang, "t_currency_saved"));
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_lang(move |code| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.set_lang(&code);
            fonts::prefer(i18n::resolve(&code));
            push_i18n(&w, &code);
            push_month(&w, &st);
            push_charts(&w, &st);
            push_debts(&w, &st);
            push_savings(&w, &st);
            push_expenses(&w, &st);
            push_projection(&w, &st);
            push_settings(&w, &st);
        });
    }

    {
        let ww = window.as_weak();
        window.on_toggle_theme(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let new_dark = !w.get_is_dark();
            w.set_is_dark(new_dark);
            apply_theme(&w, new_dark);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_font_scale_down(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.cfg.font_scale = (st.storage.cfg.font_scale - 2).max(-6);
            save_config(&st.storage.cfg);
            Palette::get(&w).set_font_offset(st.storage.cfg.font_scale as f32);
            show_toast(
                &w,
                &format!(
                    "{} {}",
                    tr(&st.storage.cfg.lang, "t_font"),
                    st.storage.cfg.font_scale
                ),
            );
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_font_scale_up(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.cfg.font_scale = (st.storage.cfg.font_scale + 2).min(8);
            save_config(&st.storage.cfg);
            Palette::get(&w).set_font_offset(st.storage.cfg.font_scale as f32);
            show_toast(
                &w,
                &format!(
                    "{} +{}",
                    tr(&st.storage.cfg.lang, "t_font"),
                    st.storage.cfg.font_scale
                ),
            );
        });
    }
}
