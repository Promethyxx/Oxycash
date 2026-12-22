// oxycash-rs - compute.rs
// Pure data computations: monthly summary and frais sync.
use std::collections::HashMap;

use crate::model::{
    AppData, Debt, ExpenseEntry, KIND_CREDIT_CARD, Line, MNAMES, MONTHS, Month, Section,
    new_debt_id,
};
use crate::money::{Money, split};
use crate::state::AppState;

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

pub struct DebtStats {
    pub planned: Money,
    pub paid: Money,
}

pub fn debt_stats(data: &AppData, id: &str) -> DebtStats {
    let mut s = DebtStats {
        planned: Money::ZERO,
        paid: data.paid_elsewhere.get(id).copied().unwrap_or_default(),
    };
    if id.is_empty() {
        return s;
    }
    for m in data.months.values() {
        for lines in [&m.income, &m.withdrawals, &m.fixed, &m.variables] {
            for l in lines.iter() {
                if l.debt_id.as_deref() != Some(id) {
                    continue;
                }
                s.planned += l.bank + l.cash;
                s.paid += l.paid();
            }
        }
    }
    s
}

pub const INVOICE_PARTIAL: i32 = 1;
pub const INVOICE_PAID: i32 = 2;
pub const INVOICE_OVERDUE: i32 = 3;

pub fn invoice_state(
    cleared: bool,
    paid: Money,
    left: Money,
    due: Option<jiff::civil::Date>,
    today: jiff::civil::Date,
) -> i32 {
    if cleared {
        INVOICE_PAID
    } else if left > Money::ZERO && due.is_some_and(|d| d < today) {
        INVOICE_OVERDUE
    } else if paid > Money::ZERO {
        INVOICE_PARTIAL
    } else {
        0
    }
}

pub struct DebtCharges {
    pub months: [Money; 12],
    pub total: Money,
}

/// Interest and fees added to a debt, month after month, from the month following the first one
/// that holds a payment (or the current month when none does). Payments, planned or made, lower
/// what is left before the next month is charged.
pub fn debt_charges(data: &AppData, debt: &Debt, current: usize) -> DebtCharges {
    let mut out = DebtCharges {
        months: [Money::ZERO; 12],
        total: Money::ZERO,
    };
    if debt.id.is_empty() || (debt.rate <= 0.0 && debt.fee.is_zero()) {
        return out;
    }
    let mut flow = [Money::ZERO; 12];
    for (mi, key) in MONTHS.iter().enumerate() {
        let Some(m) = data.months.get(*key) else {
            continue;
        };
        for lines in [&m.income, &m.withdrawals, &m.fixed, &m.variables] {
            for l in lines
                .iter()
                .filter(|l| l.debt_id.as_deref() == Some(debt.id.as_str()))
            {
                flow[mi] += l.budget_total().max(l.paid());
            }
        }
    }
    let first = flow
        .iter()
        .position(|f| *f > Money::ZERO)
        .unwrap_or(current.min(MONTHS.len() - 1));
    let base = if debt.balance_ok > Money::ZERO {
        debt.balance_ok
    } else {
        debt.balance
    };
    let mut left = base
        - data
            .paid_elsewhere
            .get(&debt.id)
            .copied()
            .unwrap_or_default();
    for (mi, spent) in flow.iter().enumerate() {
        if mi > first && left > Money::ZERO {
            let charge = Money::from(left.to_f64() * debt.rate / 1200.0) + debt.fee;
            out.months[mi] = charge;
            out.total += charge;
            left += charge;
        }
        left -= *spent;
    }
    out
}

pub fn debt_month_amounts(data: &AppData, id: &str) -> [Money; 12] {
    let mut out = [Money::ZERO; 12];
    if id.is_empty() {
        return out;
    }
    for (mi, &mk) in MONTHS.iter().enumerate() {
        if let Some(m) = data.months.get(mk) {
            for lines in [&m.income, &m.withdrawals, &m.fixed, &m.variables] {
                for l in lines.iter() {
                    if l.debt_id.as_deref() == Some(id) {
                        out[mi] += l.bank + l.cash;
                    }
                }
            }
        }
    }
    out
}

pub fn set_debt_months(
    data: &mut AppData,
    di: usize,
    amounts: &[Money; 12],
    fallback_name: &str,
) -> bool {
    if di >= data.debts.len() {
        return false;
    }
    if data.debts[di].id.is_empty() {
        data.debts[di].id = new_debt_id(di);
    }
    let id = data.debts[di].id.clone();
    let name = if data.debts[di].creditor.trim().is_empty() {
        fallback_name.to_string()
    } else {
        data.debts[di].creditor.clone()
    };
    let receivable = data.debts[di].receivable;
    let current = debt_month_amounts(data, &id);
    for mi in 0..12 {
        let target = amounts[mi].max(Money::ZERO);
        if target == current[mi] {
            continue;
        }
        let month = data
            .months
            .entry(MONTHS[mi].to_string())
            .or_insert_with(|| Month {
                name: MNAMES[mi].to_string(),
                ..Default::default()
            });
        for lines in [
            &mut month.income,
            &mut month.withdrawals,
            &mut month.fixed,
            &mut month.variables,
        ] {
            lines.retain(|l| l.debt_id.as_deref() != Some(id.as_str()) || !l.payments.is_empty());
        }
        let mut kept = Money::ZERO;
        for lines in [
            &month.income,
            &month.withdrawals,
            &month.fixed,
            &month.variables,
        ] {
            for l in lines.iter() {
                if l.debt_id.as_deref() == Some(id.as_str()) {
                    kept += l.bank + l.cash;
                }
            }
        }
        let need = target - kept;
        if need > Money::ZERO {
            let section = if receivable {
                &mut month.income
            } else {
                &mut month.variables
            };
            section.push(Line {
                name: name.clone(),
                bank: need,
                payments: vec![],
                debt_id: Some(id.clone()),
                ..Line::default()
            });
            section.sort_by_key(|a| a.name.to_lowercase());
        }
    }
    true
}

/// Moves the unpaid lines of a debt to the section matching its direction.
pub fn move_debt_lines(data: &mut AppData, id: &str, receivable: bool) {
    if id.is_empty() {
        return;
    }
    for m in data.months.values_mut() {
        let mut moved: Vec<Line> = Vec::new();
        let sources = if receivable {
            [&mut m.withdrawals, &mut m.fixed, &mut m.variables]
        } else {
            [&mut m.income, &mut m.fixed, &mut m.withdrawals]
        };
        for lines in sources {
            let mut i = 0;
            while i < lines.len() {
                if lines[i].debt_id.as_deref() == Some(id) && lines[i].payments.is_empty() {
                    moved.push(lines.remove(i));
                } else {
                    i += 1;
                }
            }
        }
        if moved.is_empty() {
            continue;
        }
        let target = if receivable {
            &mut m.income
        } else {
            &mut m.variables
        };
        target.extend(moved);
        target.sort_by_key(|a| a.name.to_lowercase());
    }
}

pub fn recurrence_amounts(
    data: &AppData,
    di: usize,
    amount: Money,
    freq: usize,
    start: usize,
) -> Option<[Money; 12]> {
    if di >= data.debts.len() || freq == 0 || start >= 12 || amount < Money::ZERO {
        return None;
    }
    let d = &data.debts[di];
    let mut out = debt_month_amounts(data, &d.id);
    let target = if d.balance_ok > Money::ZERO {
        d.balance_ok
    } else {
        d.balance
    };
    let before: Money = out[..start].iter().copied().sum();
    let mut remaining = if target > Money::ZERO {
        let elsewhere = data.paid_elsewhere.get(&d.id).copied().unwrap_or_default();
        target - before - elsewhere
    } else {
        Money::MAX
    };
    for v in out[start..].iter_mut() {
        *v = Money::ZERO;
    }
    if amount.is_zero() {
        return Some(out);
    }
    let mut mi = start;
    while mi < 12 && remaining > Money::ZERO {
        let v = amount.min(remaining);
        out[mi] = v;
        remaining -= v;
        mi += freq;
    }
    Some(out)
}

pub fn debts_for_export(data: &AppData) -> Vec<Debt> {
    data.debts
        .iter()
        .filter_map(|d| {
            let paid = debt_stats(data, &d.id).paid;
            let target = if d.balance_ok > Money::ZERO {
                d.balance_ok
            } else {
                d.balance
            };
            let left = target + debt_charges(data, d, MONTHS.len() - 1).total - paid;
            if left <= Money::ZERO {
                return None;
            }
            Some(Debt {
                id: String::new(),
                rep: d.rep.clone(),
                creditor: d.creditor.clone(),
                pursuit: d.pursuit.clone(),
                balance: left,
                balance_ok: Money::ZERO,
                status: d.status.clone(),
                date: d.date.clone(),
                receivable: d.receivable,
                kind: d.kind.clone(),
                rate: d.rate,
                fee: d.fee,
                extras: d.extras.clone(),
                notes: d.notes.clone(),
                member: d.member.clone(),
                fee_year: d.fee_year,
                modified: 0,
            })
        })
        .collect()
}

/// Make a line pay a debt, the one with `debt_id` or a new one named after the line when it is empty.
pub fn link_line_to_debt(
    data: &mut AppData,
    month: &str,
    section: Section,
    index: usize,
    debt_id: &str,
    kind: &str,
) -> bool {
    let Some(line) = data
        .months
        .get(month)
        .and_then(|m| m.section(section).get(index))
    else {
        return false;
    };
    let (name, planned) = (line.name.clone(), line.budget_total());
    let id = if debt_id.is_empty() {
        let id = new_debt_id(data.debts.len());
        data.debts.push(Debt {
            id: id.clone(),
            creditor: name,
            balance: planned,
            kind: if kind == KIND_CREDIT_CARD { kind } else { "" }.to_string(),
            ..Debt::default()
        });
        id
    } else if data.debts.iter().any(|d| d.id == debt_id) {
        debt_id.to_string()
    } else {
        return false;
    };
    if let Some(line) = data
        .months
        .get_mut(month)
        .and_then(|m| m.section_mut(section).get_mut(index))
    {
        line.debt_id = Some(id.clone());
    }
    let creditor = data
        .debts
        .iter()
        .find(|d| d.id == id)
        .map(|d| d.creditor.clone())
        .unwrap_or_default();
    rename_debt(data, &id, &creditor);
    true
}

pub fn rename_debt(data: &mut AppData, id: &str, name: &str) {
    if id.is_empty() || name.trim().is_empty() {
        return;
    }
    for d in data.debts.iter_mut() {
        if d.id == id {
            d.creditor = name.to_string();
        }
    }
    for m in data.months.values_mut() {
        for lines in [
            &mut m.income,
            &mut m.withdrawals,
            &mut m.fixed,
            &mut m.variables,
        ] {
            let mut touched = false;
            for l in lines.iter_mut() {
                if l.debt_id.as_deref() == Some(id) && l.name != name {
                    l.name = name.to_string();
                    touched = true;
                }
            }
            if touched {
                lines.sort_by_key(|a| a.name.to_lowercase());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Payment, Recurring, apply_recurring};

    fn numbers<const N: usize>(values: [Money; N]) -> [f64; N] {
        values.map(Money::to_f64)
    }

    fn line(bank: f64, cash: f64, paid: f64) -> Line {
        let mut l = Line::new("Rent");
        l.bank = bank.into();
        l.cash = cash.into();
        l.payments = vec![Payment {
            date: "2026-01-01".into(),
            amount: paid.into(),
            quick: false,
            bank_id: String::new(),
        }];
        l
    }

    #[test]
    fn line_on_bank_and_cash_is_counted_once() {
        let m = Month {
            fixed: vec![line(100.0, 50.0, 150.0)],
            ..Default::default()
        };
        let s = compute_summary(&m);
        assert_eq!(numbers([s.paid, s.paid_b, s.paid_c]), [150.0, 100.0, 50.0]);
        assert_eq!(numbers([s.topay, s.balance]), [0.0, -150.0]);
    }

    #[test]
    fn unbudgeted_payments_count_everywhere() {
        let m = Month {
            variables: vec![line(0.0, 0.0, 40.0)],
            ..Default::default()
        };
        let s = compute_summary(&m);
        assert_eq!(numbers([s.paid, s.paid_b, s.topay]), [40.0, 40.0, 0.0]);
        assert_eq!(
            numbers([s.expenses, s.balance, s.forecast]),
            [40.0, -40.0, -40.0]
        );
    }

    fn debt_data() -> AppData {
        let mut data = AppData::new_empty();
        data.debts.push(Debt {
            creditor: "Bank".into(),
            balance: 500.0.into(),
            ..Debt::default()
        });
        data
    }

    #[test]
    fn recurrence_stops_at_the_balance() {
        let out = recurrence_amounts(&debt_data(), 0, 200.0.into(), 1, 0);
        assert_eq!(
            out.map(|a| (a[0], a[1], a[2], a[3])),
            Some((200.0.into(), 200.0.into(), 100.0.into(), Money::ZERO))
        );
    }

    #[test]
    fn a_line_can_be_linked_to_a_new_or_an_existing_debt() {
        let mut data = AppData::new_empty();
        if let Some(month) = data.months.get_mut("JAN") {
            month.variables.push(line(80.0, 20.0, 0.0));
        }
        assert!(link_line_to_debt(
            &mut data,
            "JAN",
            Section::Variables,
            0,
            "",
            KIND_CREDIT_CARD
        ));
        let debt = &data.debts[0];
        assert_eq!(debt.creditor, "Rent");
        assert_eq!(debt.kind, KIND_CREDIT_CARD);
        assert_eq!(debt.balance.to_f64(), 100.0);
        let id = debt.id.clone();
        assert_eq!(
            data.months["JAN"].variables[0].debt_id.as_deref(),
            Some(id.as_str())
        );

        if let Some(month) = data.months.get_mut("FEB") {
            month.variables.push(Line::new("Other"));
        }
        assert!(link_line_to_debt(
            &mut data,
            "FEB",
            Section::Variables,
            0,
            &id,
            ""
        ));
        assert_eq!(data.months["FEB"].variables[0].name, "Rent");
        assert_eq!(data.debts.len(), 1);
        assert!(!link_line_to_debt(
            &mut data,
            "FEB",
            Section::Variables,
            0,
            "missing",
            ""
        ));
    }

    #[test]
    fn a_debt_without_rate_or_fee_never_changes() {
        let mut data = AppData::new_empty();
        data.debts.push(Debt {
            id: "d1".into(),
            balance: 1000.0.into(),
            ..Debt::default()
        });
        assert!(debt_charges(&data, &data.debts[0], 0).total.is_zero());
    }

    #[test]
    fn interest_and_fees_are_added_until_the_debt_is_paid() {
        let mut data = AppData::new_empty();
        data.debts.push(Debt {
            id: "d1".into(),
            balance: 1200.0.into(),
            rate: 12.0,
            fee: 5.0.into(),
            ..Debt::default()
        });
        if let Some(month) = data.months.get_mut("JAN") {
            month.variables.push(Line {
                bank: 200.0.into(),
                debt_id: Some("d1".into()),
                ..Line::new("Card")
            });
        }
        let charges = debt_charges(&data, &data.debts[0], 0);
        assert_eq!(charges.months[0], Money::ZERO);
        assert_eq!(charges.months[1].to_f64(), 15.0);
        assert_eq!(charges.months[2].to_f64(), 15.15);
        assert!(charges.total > Money::from(100.0));
    }

    #[test]
    fn receivable_debts_are_written_as_income() {
        let mut data = debt_data();
        data.debts[0].receivable = true;
        let mut amounts = [Money::ZERO; 12];
        amounts[2] = 80.0.into();
        assert!(set_debt_months(&mut data, 0, &amounts, "Debt"));
        let m = &data.months[MONTHS[2]];
        assert_eq!(m.income.len(), 1);
        assert!(m.variables.is_empty());
        assert_eq!(debt_month_amounts(&data, &data.debts[0].id), amounts);

        let id = data.debts[0].id.clone();
        move_debt_lines(&mut data, &id, false);
        let m = &data.months[MONTHS[2]];
        assert!(m.income.is_empty());
        assert_eq!(m.variables.len(), 1);
    }

    #[test]
    fn debt_months_are_written_to_the_budget() {
        let mut data = debt_data();
        let mut amounts = [Money::ZERO; 12];
        amounts[2] = 186.0.into();
        assert!(set_debt_months(&mut data, 0, &amounts, "Debt"));
        assert_eq!(debt_month_amounts(&data, &data.debts[0].id), amounts);
    }

    #[test]
    fn recurring_lines_are_propagated() {
        let mut data = AppData::new_empty();
        if let Some(m) = data.months.get_mut("JAN") {
            let mut l = Line::new("Rent");
            l.recurring = Some(Recurring {
                freq: 3,
                start: "JAN".into(),
            });
            m.fixed.push(l);
        }
        apply_recurring(&mut data);
        let count = data.months.values().filter(|m| !m.fixed.is_empty()).count();
        assert_eq!(count, 4);
    }

    fn debt_line(name: &str, bank: f64, paid: f64) -> Line {
        let mut l = line(bank, 0.0, paid);
        l.name = name.into();
        l.debt_id = Some("d1".into());
        l
    }

    fn data_with_debt(balance: f64, balance_ok: f64) -> AppData {
        let mut data = AppData::new_empty();
        data.debts.push(Debt {
            id: "d1".into(),
            creditor: "Bank".into(),
            balance: balance.into(),
            balance_ok: balance_ok.into(),
            ..Debt::default()
        });
        data
    }

    fn month_mut<'a>(data: &'a mut AppData, key: &str) -> &'a mut Month {
        data.months.entry(key.to_string()).or_default()
    }

    #[test]
    fn an_empty_month_has_no_totals() {
        let s = compute_summary(&Month::default());
        assert_eq!(
            [
                s.income,
                s.paid,
                s.topay,
                s.forecast,
                s.balance,
                s.withdrawals,
                s.expenses
            ],
            [Money::ZERO; 7]
        );
    }

    #[test]
    fn withdrawals_move_money_from_bank_to_cash() {
        let m = Month {
            income: vec![line(1000.0, 0.0, 1000.0)],
            withdrawals: vec![line(200.0, 0.0, 150.0)],
            variables: vec![line(0.0, 100.0, 60.0)],
            ..Default::default()
        };
        let s = compute_summary(&m);
        assert_eq!(
            numbers([s.income, s.income_b, s.income_c]),
            [1000.0, 1000.0, 0.0]
        );
        assert_eq!(numbers([s.paid, s.paid_b, s.paid_c]), [210.0, 150.0, 60.0]);
        assert_eq!(numbers([s.topay, s.topay_b, s.topay_c]), [40.0, 0.0, 40.0]);
        assert_eq!(
            numbers([s.forecast, s.forecast_b, s.forecast_c]),
            [900.0, 800.0, 100.0]
        );
        assert_eq!(
            numbers([s.balance, s.balance_b, s.balance_c]),
            [940.0, 850.0, 90.0]
        );
        assert_eq!(numbers([s.withdrawals, s.expenses]), [200.0, 100.0]);
    }

    #[test]
    fn an_invoice_is_paid_partial_or_overdue() {
        let today = jiff::civil::date(2026, 12, 20);
        let past = Some(jiff::civil::date(2026, 12, 1));
        let future = Some(jiff::civil::date(2027, 1, 1));
        let state = |cleared, paid: f64, left: f64, due| {
            invoice_state(cleared, paid.into(), left.into(), due, today)
        };
        assert_eq!(state(true, 100.0, 0.0, past), INVOICE_PAID);
        assert_eq!(state(false, 40.0, 60.0, past), INVOICE_OVERDUE);
        assert_eq!(state(false, 40.0, 60.0, future), INVOICE_PARTIAL);
        assert_eq!(state(false, 0.0, 100.0, future), 0);
        assert_eq!(state(false, 0.0, 100.0, None), 0);
    }

    #[test]
    fn debt_stats_add_payments_made_in_other_years() {
        let mut data = data_with_debt(500.0, 0.0);
        month_mut(&mut data, "JAN")
            .variables
            .push(debt_line("Bank", 100.0, 40.0));
        data.paid_elsewhere.insert("d1".into(), 25.0.into());
        let s = debt_stats(&data, "d1");
        assert_eq!(numbers([s.planned, s.paid]), [100.0, 65.0]);
        let none = debt_stats(&data, "");
        assert_eq!(numbers([none.planned, none.paid]), [0.0, 0.0]);
    }

    #[test]
    fn recurrence_follows_the_frequency_and_the_start_month() {
        let out = recurrence_amounts(&data_with_debt(500.0, 0.0), 0, 200.0.into(), 2, 1);
        assert_eq!(
            out.map(numbers),
            Some([
                0.0, 200.0, 0.0, 200.0, 0.0, 100.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0
            ])
        );
    }

    #[test]
    fn recurrence_targets_the_agreed_balance_when_there_is_one() {
        let out = recurrence_amounts(&data_with_debt(500.0, 300.0), 0, 200.0.into(), 1, 0);
        assert_eq!(
            out.map(|a| (a[0], a[1], a[2])),
            Some((200.0.into(), 100.0.into(), Money::ZERO))
        );
    }

    #[test]
    fn recurrence_rejects_invalid_input() {
        let data = data_with_debt(500.0, 0.0);
        assert_eq!(recurrence_amounts(&data, 1, 100.0.into(), 1, 0), None);
        assert_eq!(recurrence_amounts(&data, 0, 100.0.into(), 0, 0), None);
        assert_eq!(recurrence_amounts(&data, 0, 100.0.into(), 1, 12), None);
        assert_eq!(recurrence_amounts(&data, 0, (-1.0).into(), 1, 0), None);
    }

    #[test]
    fn lowering_a_debt_month_keeps_the_lines_already_paid() {
        let mut data = data_with_debt(500.0, 0.0);
        month_mut(&mut data, "JAN")
            .variables
            .push(debt_line("Bank", 100.0, 100.0));
        let mut amounts = [Money::ZERO; 12];
        assert!(set_debt_months(&mut data, 0, &amounts, "Debt"));
        assert_eq!(debt_month_amounts(&data, "d1")[0], 100.0.into());
        amounts[0] = 300.0.into();
        assert!(set_debt_months(&mut data, 0, &amounts, "Debt"));
        assert_eq!(debt_month_amounts(&data, "d1")[0], 300.0.into());
        assert_eq!(month_mut(&mut data, "JAN").variables.len(), 2);
        assert!(!set_debt_months(&mut data, 3, &amounts, "Debt"));
    }

    #[test]
    fn fully_paid_debts_are_left_out_of_the_export() {
        let mut data = data_with_debt(300.0, 0.0);
        data.debts.push(Debt {
            id: "d2".into(),
            creditor: "Shop".into(),
            balance: 100.0.into(),
            ..Debt::default()
        });
        data.paid_elsewhere.insert("d1".into(), 50.0.into());
        data.paid_elsewhere.insert("d2".into(), 100.0.into());
        let out = debts_for_export(&data);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].creditor, "Bank");
        assert_eq!(out[0].balance, 250.0.into());
        assert!(out[0].id.is_empty());
        assert_eq!(out[0].balance_ok, Money::ZERO);
    }

    #[test]
    fn renaming_a_debt_renames_and_sorts_its_lines() {
        let mut data = data_with_debt(500.0, 0.0);
        let month = month_mut(&mut data, "JAN");
        month.variables.push(Line::new("Beta"));
        month.variables.push(debt_line("Zeta", 10.0, 0.0));
        rename_debt(&mut data, "d1", "Alpha");
        let names: Vec<_> = month_mut(&mut data, "JAN")
            .variables
            .iter()
            .map(|l| l.name.clone())
            .collect();
        assert_eq!(names, ["Alpha", "Beta"]);
        assert_eq!(data.debts[0].creditor, "Alpha");
        rename_debt(&mut data, "d1", "  ");
        rename_debt(&mut data, "", "Other");
        assert_eq!(data.debts[0].creditor, "Alpha");
    }
}
