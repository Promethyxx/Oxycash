// oxycash-rs - push/expenses.rs
use slint::{ModelRc, VecModel};

use crate::i18n;
use crate::model::ExpenseEntry;
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, ExpenseLine, ExpenseSection};

fn make_expense_section(label: &str, lines: &[ExpenseEntry]) -> ExpenseSection {
    let mut sec_total = Money::ZERO;
    let el: Vec<ExpenseLine> = lines
        .iter()
        .map(|fl| {
            let t: Money = fl.monthly.iter().copied().sum();
            sec_total += t;
            ExpenseLine {
                name: fl.name.clone().into(),
                m0: fl.monthly[0].to_f32(),
                m1: fl.monthly[1].to_f32(),
                m2: fl.monthly[2].to_f32(),
                m3: fl.monthly[3].to_f32(),
                m4: fl.monthly[4].to_f32(),
                m5: fl.monthly[5].to_f32(),
                m6: fl.monthly[6].to_f32(),
                m7: fl.monthly[7].to_f32(),
                m8: fl.monthly[8].to_f32(),
                m9: fl.monthly[9].to_f32(),
                m10: fl.monthly[10].to_f32(),
                m11: fl.monthly[11].to_f32(),
                total: t.to_f32(),
            }
        })
        .collect();
    ExpenseSection {
        label: label.into(),
        lines: ModelRc::new(VecModel::from(el)),
        total: sec_total.to_f32(),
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
