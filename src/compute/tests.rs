use super::*;
use crate::model::{AppData, Debt, KIND_CREDIT_CARD, Section};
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
