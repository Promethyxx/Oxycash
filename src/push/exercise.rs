use slint::Global;

use crate::i18n::tr;
use crate::model::MONTHS;
use crate::state::AppState;
use crate::{AppWindow, Exercise};

const MONTH_KEYS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "mai", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

pub fn push_exercise(window: &AppWindow, state: &AppState) {
    let books = &state.storage.data.books;
    let shown = MONTHS
        .iter()
        .position(|&m| m == state.current_month)
        .unwrap_or(0);
    let exercise = books.exercise_of(state.storage.cfg.year, shown);
    let view = Exercise::get(window);
    view.set_start_month(i32::from(books.start_month()));
    view.set_start_name(
        tr(
            &state.storage.cfg.lang,
            MONTH_KEYS[usize::from(books.start_month()) - 1],
        )
        .into(),
    );
    view.set_label(books.exercise_label(exercise).into());
}
