//! Membership fees are receivable debts, followed like any other invoice.
use jiff::ToSpan;
use jiff::civil::Date;

use crate::model::{AppData, Debt};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Member;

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
    }
}
