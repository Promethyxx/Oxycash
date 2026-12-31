use crate::model::{
    AppData, Debt, KIND_CREDIT_CARD, Line, MNAMES, MONTHS, Month, Section, new_debt_id,
};
use crate::money::Money;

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
