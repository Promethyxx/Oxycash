// oxycash-rs - push/expenses.rs
use slint::{ModelRc, SharedString, VecModel};

use crate::i18n;
use crate::model::{ExpenseEntry, fmt};
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, ExpenseLine, ExpenseSection};

/// Empty when there is nothing to show.
fn positive(amount: Money) -> SharedString {
    if amount > Money::ZERO {
        fmt(amount).into()
    } else {
        SharedString::default()
    }
}

fn make_expense_section(label: &str, lines: &[ExpenseEntry]) -> ExpenseSection {
    let mut sec_total = Money::ZERO;
    let el: Vec<ExpenseLine> = lines
        .iter()
        .map(|fl| {
            let t: Money = fl.monthly.iter().copied().sum();
            sec_total += t;
            ExpenseLine {
                name: fl.name.clone().into(),
                m0: positive(fl.monthly[0]),
                m1: positive(fl.monthly[1]),
                m2: positive(fl.monthly[2]),
                m3: positive(fl.monthly[3]),
                m4: positive(fl.monthly[4]),
                m5: positive(fl.monthly[5]),
                m6: positive(fl.monthly[6]),
                m7: positive(fl.monthly[7]),
                m8: positive(fl.monthly[8]),
                m9: positive(fl.monthly[9]),
                m10: positive(fl.monthly[10]),
                m11: positive(fl.monthly[11]),
                total: positive(t),
            }
        })
        .collect();
    ExpenseSection {
        label: label.into(),
        lines: ModelRc::new(VecModel::from(el)),
        total: fmt(sec_total).into(),
    }
}

pub fn push_expenses(window: &AppWindow, state: &AppState) {
    let expenses = &state.storage.data.expenses;
    let tr = i18n::get_translations(&state.storage.cfg.lang);
    let l = |k: &str| -> String { tr.get(k).copied().unwrap_or(k).to_string() };
    window.set_expenses_fixed(make_expense_section(&l("sec_fixed"), &expenses.fixed));
    window.set_expenses_occasional(make_expense_section(
        &l("sec_variable"),
        &expenses.occasional,
    ));
    window.set_expenses_withdrawals(make_expense_section(
        &l("sec_withdrawals"),
        &expenses.withdrawals,
    ));
}
