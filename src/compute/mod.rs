// oxycash-rs - compute.rs
// Pure data computations: monthly summary and frais sync.
use std::collections::HashMap;

use crate::model::{ExpenseEntry, Line, MONTHS, Month};
use crate::money::{Money, split};
use crate::state::AppState;

mod debts;
pub use debts::{
    INVOICE_OVERDUE, INVOICE_PAID, INVOICE_PARTIAL, debt_charges, debt_month_amounts, debt_stats,
    debts_for_export, invoice_state, link_line_to_debt, move_debt_lines, recurrence_amounts,
    rename_debt, set_debt_months,
};

// ── Monthly summary ───────────────────────────────────────────────────────────

pub struct MonthSummary {
    pub income: Money,
    pub income_b: Money,
    pub income_c: Money,
    pub paid: Money,
    pub paid_b: Money,
    pub paid_c: Money,
    pub topay: Money,
    pub topay_b: Money,
    pub topay_c: Money,
    pub forecast: Money,
    pub forecast_b: Money,
    pub forecast_c: Money,
    pub balance: Money,
    pub balance_b: Money,
    pub balance_c: Money,
    pub withdrawals: Money,
    pub expenses: Money,
}

/// Monthly totals. A line budgeted on both bank and cash splits its payments proportionally.
pub fn compute_summary(m: &Month) -> MonthSummary {
    let bank = |lines: &[Line]| lines.iter().map(|l| l.budget().0).sum::<Money>();
    let cash = |lines: &[Line]| lines.iter().map(|l| l.budget().1).sum::<Money>();
    let paid = |lines: &[Line]| {
        lines.iter().fold((Money::ZERO, Money::ZERO), |(b, c), l| {
            let (bank, cash) = l.budget();
            let (pb, pc) = split(l.paid(), bank, cash);
            (b + pb, c + pc)
        })
    };

    let (rev_b, rev_c) = (bank(&m.income), cash(&m.income));
    let (got_b, got_c) = paid(&m.income);
    let to_withdraw = bank(&m.withdrawals);
    let withdrawn = m.withdrawals.iter().map(Line::paid).sum::<Money>();

    let dep_b = bank(&m.fixed) + bank(&m.variables);
    let dep_c = cash(&m.fixed) + cash(&m.variables);
    let (fix_b, fix_c) = paid(&m.fixed);
    let (var_b, var_c) = paid(&m.variables);
    let (spent_b, spent_c) = (fix_b + var_b, fix_c + var_c);

    let paid_b = spent_b + withdrawn;
    let topay_b = dep_b - spent_b;
    let topay_c = dep_c - spent_c;
    let forecast_b = rev_b - dep_b - to_withdraw;
    let forecast_c = rev_c + to_withdraw - dep_c;
    let balance_b = got_b - paid_b;
    let balance_c = withdrawn + got_c - spent_c;

    MonthSummary {
        income: rev_b + rev_c,
        income_b: rev_b,
        income_c: rev_c,
        paid: paid_b + spent_c,
        paid_b,
        paid_c: spent_c,
        topay: topay_b + topay_c,
        topay_b,
        topay_c,
        forecast: forecast_b + forecast_c,
        forecast_b,
        forecast_c,
        balance: balance_b + balance_c,
        balance_b,
        balance_c,
        withdrawals: to_withdraw,
        expenses: dep_b + dep_c,
    }
}

// ── Frais sync ────────────────────────────────────────────────────────────────

/// Rebuild the frais (expenses) table entirely from monthly budget lines.
/// Called after any line mutation so the expenses tab stays in sync.
pub fn sync_expenses_from_months(state: &mut AppState) {
    let mut fixed: HashMap<String, [Money; 12]> = HashMap::new();
    let mut occasional: HashMap<String, [Money; 12]> = HashMap::new();
    let mut withdrawals: HashMap<String, [Money; 12]> = HashMap::new();

    for (mi, &mk) in MONTHS.iter().enumerate() {
        let m = match state.storage.data.months.get(mk) {
            Some(m) => m,
            None => continue,
        };
        for line in &m.fixed {
            let slot = &mut fixed.entry(line.name.clone()).or_insert([Money::ZERO; 12])[mi];
            *slot += line.budget_total();
        }
        for line in &m.variables {
            let slot = &mut occasional
                .entry(line.name.clone())
                .or_insert([Money::ZERO; 12])[mi];
            *slot += line.budget_total();
        }
        for line in &m.withdrawals {
            let slot = &mut withdrawals
                .entry(line.name.clone())
                .or_insert([Money::ZERO; 12])[mi];
            *slot += line.budget().0;
        }
    }

    let to_vec = |map: HashMap<String, [Money; 12]>| -> Vec<ExpenseEntry> {
        let mut v: Vec<ExpenseEntry> = map
            .into_iter()
            .map(|(name, monthly)| ExpenseEntry { name, monthly })
            .collect();
        v.sort_by_key(|a| a.name.to_lowercase());
        v
    };

    state.storage.data.expenses.fixed = to_vec(fixed);
    state.storage.data.expenses.occasional = to_vec(occasional);
    state.storage.data.expenses.withdrawals = to_vec(withdrawals);
}

// ── Debts ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests;
