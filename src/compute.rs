// oxycash-rs - compute.rs
// Pure data computations: monthly summary and frais sync.
use std::collections::HashMap;

use crate::model::{AppData, Debt, ExpenseEntry, Line, MNAMES, MONTHS, Month, new_debt_id};
use crate::money::{self, amount, cents, round2, split};
use crate::state::AppState;

// ── Monthly summary ───────────────────────────────────────────────────────────

pub struct MonthSummary {
    pub income: f64,
    pub income_b: f64,
    pub income_c: f64,
    pub paid: f64,
    pub paid_b: f64,
    pub paid_c: f64,
    pub topay: f64,
    pub topay_b: f64,
    pub topay_c: f64,
    pub forecast: f64,
    pub forecast_b: f64,
    pub forecast_c: f64,
    pub balance: f64,
    pub balance_b: f64,
    pub balance_c: f64,
    pub withdrawals: f64,
    pub expenses: f64,
}

/// Monthly totals. A line budgeted on both bank and cash splits its payments proportionally.
pub fn compute_summary(m: &Month) -> MonthSummary {
    let bank = |lines: &[Line]| lines.iter().map(|l| cents(l.budget().0)).sum::<i64>();
    let cash = |lines: &[Line]| lines.iter().map(|l| cents(l.budget().1)).sum::<i64>();
    let paid = |lines: &[Line]| {
        lines.iter().fold((0, 0), |(b, c), l| {
            let (bank, cash) = l.budget();
            let (pb, pc) = split(l.paid(), bank, cash);
            (b + cents(pb), c + cents(pc))
        })
    };

    let (rev_b, rev_c) = (bank(&m.income), cash(&m.income));
    let (got_b, got_c) = paid(&m.income);
    let to_withdraw = bank(&m.withdrawals);
    let withdrawn = m.withdrawals.iter().map(|l| cents(l.paid())).sum::<i64>();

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
        income: amount(rev_b + rev_c),
        income_b: amount(rev_b),
        income_c: amount(rev_c),
        paid: amount(paid_b + spent_c),
        paid_b: amount(paid_b),
        paid_c: amount(spent_c),
        topay: amount(topay_b + topay_c),
        topay_b: amount(topay_b),
        topay_c: amount(topay_c),
        forecast: amount(forecast_b + forecast_c),
        forecast_b: amount(forecast_b),
        forecast_c: amount(forecast_c),
        balance: amount(balance_b + balance_c),
        balance_b: amount(balance_b),
        balance_c: amount(balance_c),
        withdrawals: amount(to_withdraw),
        expenses: amount(dep_b + dep_c),
    }
}

// ── Frais sync ────────────────────────────────────────────────────────────────

/// Rebuild the frais (expenses) table entirely from monthly budget lines.
/// Called after any line mutation so the expenses tab stays in sync.
pub fn sync_expenses_from_months(state: &mut AppState) {
    let mut fixed: HashMap<String, [f64; 12]> = HashMap::new();
    let mut occasional: HashMap<String, [f64; 12]> = HashMap::new();
    let mut withdrawals: HashMap<String, [f64; 12]> = HashMap::new();

    for (mi, &mk) in MONTHS.iter().enumerate() {
        let m = match state.storage.data.months.get(mk) {
            Some(m) => m,
            None => continue,
        };
        for line in &m.fixed {
            let slot = &mut fixed.entry(line.name.clone()).or_insert([0.0; 12])[mi];
            *slot = round2(*slot + line.budget_total());
        }
        for line in &m.variables {
            let slot = &mut occasional.entry(line.name.clone()).or_insert([0.0; 12])[mi];
            *slot = round2(*slot + line.budget_total());
        }
        for line in &m.withdrawals {
            let slot = &mut withdrawals.entry(line.name.clone()).or_insert([0.0; 12])[mi];
            *slot = round2(*slot + line.budget().0);
        }
    }

    let to_vec = |map: HashMap<String, [f64; 12]>| -> Vec<ExpenseEntry> {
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
    pub planned: f64,
    pub paid: f64,
}

pub fn debt_stats(data: &AppData, id: &str) -> DebtStats {
    let mut s = DebtStats {
        planned: 0.0,
        paid: data.paid_elsewhere.get(id).copied().unwrap_or(0.0),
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
                s.planned = round2(s.planned + l.bank + l.cash);
                s.paid = round2(s.paid + l.paid());
            }
        }
    }
    s
}

pub fn debt_month_amounts(data: &AppData, id: &str) -> [f64; 12] {
    let mut out = [0.0; 12];
    if id.is_empty() {
        return out;
    }
    for (mi, &mk) in MONTHS.iter().enumerate() {
        if let Some(m) = data.months.get(mk) {
            for lines in [&m.income, &m.withdrawals, &m.fixed, &m.variables] {
                for l in lines.iter() {
                    if l.debt_id.as_deref() == Some(id) {
                        out[mi] = round2(out[mi] + l.bank + l.cash);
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
    amounts: &[f64; 12],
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
    let current = debt_month_amounts(data, &id);
    for mi in 0..12 {
        let target = round2(amounts[mi]).max(0.0);
        if (target - round2(current[mi])).abs() < 0.005 {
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
        let mut kept = 0.0;
        for lines in [
            &month.income,
            &month.withdrawals,
            &month.fixed,
            &month.variables,
        ] {
            for l in lines.iter() {
                if l.debt_id.as_deref() == Some(id.as_str()) {
                    kept = round2(kept + l.bank + l.cash);
                }
            }
        }
        let need = round2(target - kept);
        if need > 0.005 {
            month.variables.push(Line {
                name: name.clone(),
                bank: need,
                cash: 0.0,
                payments: vec![],
                debt_id: Some(id.clone()),
                ..Line::default()
            });
            month.variables.sort_by_key(|a| a.name.to_lowercase());
        }
    }
    true
}

pub fn recurrence_amounts(
    data: &AppData,
    di: usize,
    amount: f64,
    freq: usize,
    start: usize,
) -> Option<[f64; 12]> {
    if di >= data.debts.len() || freq == 0 || start >= 12 || amount.is_nan() || amount < 0.0 {
        return None;
    }
    let d = &data.debts[di];
    let mut out = debt_month_amounts(data, &d.id);
    let target = if d.balance_ok > 0.0 {
        d.balance_ok
    } else {
        d.balance
    };
    let before = money::sum(out[..start].iter().copied());
    let mut remaining = if target > 0.0 {
        let elsewhere = data.paid_elsewhere.get(&d.id).copied().unwrap_or(0.0);
        round2(target - before - elsewhere)
    } else {
        f64::MAX
    };
    for v in out[start..].iter_mut() {
        *v = 0.0;
    }
    if amount < 0.005 {
        return Some(out);
    }
    let mut mi = start;
    while mi < 12 && remaining > 0.005 {
        let v = round2(amount.min(remaining));
        out[mi] = v;
        remaining = round2(remaining - v);
        mi += freq;
    }
    Some(out)
}

pub fn debts_for_export(data: &AppData) -> Vec<Debt> {
    data.debts
        .iter()
        .filter_map(|d| {
            let paid = debt_stats(data, &d.id).paid;
            let target = if d.balance_ok > 0.0 {
                d.balance_ok
            } else {
                d.balance
            };
            let left = round2(target - paid);
            if left <= 0.005 {
                return None;
            }
            Some(Debt {
                id: String::new(),
                rep: d.rep.clone(),
                creditor: d.creditor.clone(),
                pursuit: d.pursuit.clone(),
                balance: left,
                balance_ok: 0.0,
                status: d.status.clone(),
                date: d.date.clone(),
            })
        })
        .collect()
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

    fn line(bank: f64, cash: f64, paid: f64) -> Line {
        let mut l = Line::new("Rent");
        l.bank = bank;
        l.cash = cash;
        l.payments = vec![Payment {
            date: "2026-01-01".into(),
            amount: paid,
            quick: false,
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
        assert_eq!((s.paid, s.paid_b, s.paid_c), (150.0, 100.0, 50.0));
        assert_eq!((s.topay, s.balance), (0.0, -150.0));
    }

    #[test]
    fn unbudgeted_payments_count_everywhere() {
        let m = Month {
            variables: vec![line(0.0, 0.0, 40.0)],
            ..Default::default()
        };
        let s = compute_summary(&m);
        assert_eq!((s.paid, s.paid_b, s.topay), (40.0, 40.0, 0.0));
        assert_eq!((s.expenses, s.balance, s.forecast), (40.0, -40.0, -40.0));
    }

    fn debt_data() -> AppData {
        let mut data = AppData::new_empty();
        data.debts.push(Debt {
            creditor: "Bank".into(),
            balance: 500.0,
            ..Debt::default()
        });
        data
    }

    #[test]
    fn recurrence_stops_at_the_balance() {
        let out = recurrence_amounts(&debt_data(), 0, 200.0, 1, 0);
        assert_eq!(
            out.map(|a| (a[0], a[1], a[2], a[3])),
            Some((200.0, 200.0, 100.0, 0.0))
        );
    }

    #[test]
    fn debt_months_are_written_to_the_budget() {
        let mut data = debt_data();
        let mut amounts = [0.0; 12];
        amounts[2] = 186.0;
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
}
