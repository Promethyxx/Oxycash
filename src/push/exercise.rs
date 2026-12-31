use slint::Global;

use crate::accounting::exercise::statement;
use crate::i18n::tr;
use crate::model::{MONTHS, Mode, fmt, fmt_sign};
use crate::state::AppState;
use crate::{AppWindow, Details, Exercise};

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
    Details::get(window).set_accounting(state.storage.data.mode() == Mode::Accounting);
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
    push_month_lock(window, state);
}

/// Whether the shown month belongs to a closed year.
pub fn push_month_lock(window: &AppWindow, state: &AppState) {
    let shown = MONTHS.iter().position(|&m| m == state.current_month);
    let year = state.storage.cfg.year;
    let books = &state.storage.data.books;
    Exercise::get(window).set_locked(shown.is_some_and(|month| books.is_closed(year, month)));
}
