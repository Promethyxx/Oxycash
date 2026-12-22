//! Membership fees are receivable debts, followed like any other invoice.
use jiff::ToSpan;
use jiff::civil::Date;

use crate::compute::debt_stats;
use crate::model::{AppData, Debt, Member};
use crate::money::Money;

/// Days a member has to pay a fee.
const PAYMENT_DAYS: i64 = 30;

/// Invoice every member who has a fee and was not invoiced for this year yet.
pub fn create_fees(data: &mut AppData, exercise: i16, label: &str, today: Date) -> usize {
    let due = today
        .checked_add(PAYMENT_DAYS.days())
        .unwrap_or(today)
        .to_string();
    let mut created = 0;
    for member in &data.members {
        if member.id.is_empty()
            || member.name.is_empty()
            || member.fee.is_zero()
            || fee_of(&data.debts, &member.id, exercise).is_some()
        {
            continue;
        }
        data.debts.push(Debt {
            creditor: member.name.clone(),
            rep: label.to_string(),
            balance: member.fee,
            date: due.clone(),
            receivable: true,
            member: member.id.clone(),
            fee_year: exercise,
            ..Debt::default()
        });
        created += 1;
    }
    created
}

pub fn fee_of<'a>(debts: &'a [Debt], member: &str, exercise: i16) -> Option<&'a Debt> {
    debts
        .iter()
        .find(|d| d.member == member && d.fee_year == exercise)
}

/// The member an invoice is made out to: the linked one, or else the one of this name.
pub fn client_of<'a>(members: &'a [Member], debt: &Debt) -> Option<&'a Member> {
    let name = debt.creditor.trim().to_lowercase();
    members
        .iter()
        .find(|m| !debt.member.is_empty() && m.id == debt.member)
        .or_else(|| {
            members
                .iter()
                .find(|m| !name.is_empty() && m.name.to_lowercase() == name)
        })
}

/// The invoices still waiting for money, with what is left of each.
pub fn open_invoices(data: &AppData) -> Vec<(&Debt, Money)> {
    data.debts
        .iter()
        .filter(|d| d.receivable)
        .filter_map(|d| {
            let target = if d.balance_ok > Money::ZERO {
                d.balance_ok
            } else {
                d.balance
            };
            let left = target - debt_stats(data, &d.id).paid;
            (left > Money::ZERO).then_some((d, left))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fee_is_invoiced_once_a_year() {
        let mut data = AppData::new_empty();
        data.members.push(Member {
            id: "m1".into(),
            name: "Anne".into(),
            fee: 50.0.into(),
            ..Member::default()
        });
        data.members.push(Member {
            id: "m2".into(),
            name: "Client".into(),
            ..Member::default()
        });
        let today = jiff::civil::date(2026, 12, 20);
        assert_eq!(create_fees(&mut data, 2026, "Fee 2026", today), 1);
        assert_eq!(create_fees(&mut data, 2026, "Fee 2026", today), 0);
        assert_eq!(data.debts[0].date, "2027-01-19");
        assert!(data.debts[0].receivable);
        assert_eq!(create_fees(&mut data, 2027, "Fee 2027", today), 1);
        assert_eq!(open_invoices(&data).len(), 2);
        let typed = Debt {
            creditor: " client ".into(),
            ..Debt::default()
        };
        let found = client_of(&data.members, &typed).map(|m| m.id.as_str());
        assert_eq!(found, Some("m2"));
    }
}
