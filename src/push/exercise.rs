use slint::Global;

use crate::exercise::{carried, statement};
use crate::i18n::tr;
use crate::model::{MONTHS, fmt, fmt_sign};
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
    view.set_closed(books.closed_on(exercise).unwrap_or_default().into());
    view.set_frozen(!books.closed.is_empty());
    view.set_label(books.exercise_label(exercise).into());
    let year = state.storage.cfg.year;
    let opening = books.opening_exercise == exercise;
    let show = |amount| {
        if opening {
            fmt(amount).into()
        } else {
            "".into()
        }
    };
    view.set_opening_bank(show(books.opening_bank));
    view.set_opening_cash(show(books.opening_cash));
    let sheet = statement(&state.storage.data, year, exercise);
    view.set_bank(fmt_sign(sheet.funds.bank).into());
    view.set_cash(fmt_sign(sheet.funds.cash).into());
    view.set_receivables(fmt(sheet.receivables).into());
    view.set_debts(fmt(sheet.debts).into());
    view.set_net(fmt_sign(sheet.net()).into());
    super::push_members(window, state, exercise);
    push_carried(window, state);
}

/// The carried balance shown under the cards of a month.
pub fn push_carried(window: &AppWindow, state: &AppState) {
    let shown = MONTHS.iter().position(|&m| m == state.current_month);
    let year = state.storage.cfg.year;
    let data = &state.storage.data;
    let view = Exercise::get(window);
    let before = shown.and_then(|month| carried(data, year, (year, month)));
    let after =
        shown.and_then(|month| carried(data, year, (year + (month / 11) as i16, (month + 1) % 12)));
    view.set_locked(shown.is_some_and(|month| data.books.is_closed(year, month)));
    view.set_has_carried(after.is_some());
    let before = before.unwrap_or_default();
    let after = after.unwrap_or_default();
    view.set_carried_bank(fmt_sign(before.bank).into());
    view.set_carried_cash(fmt_sign(before.cash).into());
    view.set_available(fmt_sign(after.total()).into());
}
