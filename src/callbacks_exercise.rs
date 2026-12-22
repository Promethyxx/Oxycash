use slint::{ComponentHandle, Global};

use crate::annual_report;
use crate::callbacks_settings::save_file;
use crate::i18n::tr;
use crate::model::MONTHS;
use crate::money;
use crate::push::push_exercise;
use crate::state::{AppState, Shared, lock};
use crate::ui_helpers::show_toast;
use crate::{AppWindow, Exercise};

pub fn register(window: &AppWindow, state: &Shared) {
    let view = Exercise::get(window);
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_set_start_month(move |month| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            // Moving the start would redraw what has been closed
            if !st.storage.data.books.closed.is_empty() {
                return;
            }
            st.storage.data.books.fiscal_start = u8::try_from(month.clamp(1, 12)).unwrap_or(1);
            st.storage.save();
            push_exercise(&w, &st);
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_set_opening(move |bank, cash| {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            let exercise = shown_exercise(&st);
            let books = &mut st.storage.data.books;
            if books.closed_on(exercise).is_some() {
                return;
            }
            books.opening_exercise = exercise;
            books.opening_bank = money::parse(&bank).unwrap_or_default();
            books.opening_cash = money::parse(&cash).unwrap_or_default();
            st.storage.save();
            push_exercise(&w, &st);
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_toggle_closed(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let mut st = lock(&state);
            let exercise = shown_exercise(&st);
            let today = jiff::ZonedDateTime::now().date().to_string();
            let books = &mut st.storage.data.books;
            if books.closed_on(exercise).is_some() {
                books.reopen(exercise, &today);
            } else {
                books.close(exercise, today);
            }
            st.storage.save();
            push_exercise(&w, &st);
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        view.on_export_report(move || {
            let Some(w) = weak.upgrade() else {
                return;
            };
            let st = lock(&state);
            let exercise = shown_exercise(&st);
            let lang = st.storage.cfg.lang.clone();
            let profile = st.storage.active_profile();
            let file = format!("Oxycash_{}_{exercise}.pdf", profile.slug);
            let bytes = annual_report::build(
                &st.storage.data,
                &lang,
                &profile.name,
                st.storage.cfg.year,
                exercise,
            );
            drop(st);
            match bytes {
                Ok(bytes) => save_file(&w, &lang, &file, "pdf", &bytes),
                Err(e) => show_toast(&w, &format!("{}: {e}", tr(&lang, "t_error"))),
            }
        });
    }
}

fn shown_exercise(state: &AppState) -> i16 {
    let month = MONTHS
        .iter()
        .position(|&m| m == state.current_month)
        .unwrap_or(0);
    state
        .storage
        .data
        .books
        .exercise_of(state.storage.cfg.year, month)
}
