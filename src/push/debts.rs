// oxycash-rs - push/debts.rs
use slint::{ModelRc, SharedString, VecModel};

use crate::compute::{
    INVOICE_OVERDUE, debt_charges, debt_month_amounts, debt_stats, invoice_state,
};
use crate::model::{KIND_CREDIT_CARD, MONTHS, Mode, detect_budget_month, fmt, key_of, parse_due};
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, DebtItem, NoteItem};

pub fn push_debts(window: &AppWindow, state: &AppState) {
    let debts = &state.storage.data.debts;

    let total_due = debts
        .iter()
        .filter(|d| !d.receivable)
        .map(|d| d.balance)
        .sum::<Money>();
    let total_neg = debts
        .iter()
        .filter(|d| !d.receivable)
        .map(|d| d.balance_ok)
        .sum::<Money>();
    let total_owed = debts
        .iter()
        .filter(|d| d.receivable)
        .map(|d| d.balance)
        .sum::<Money>();
    let mode = state.storage.data.mode();
    let has_receivable = mode == Mode::Budget && debts.iter().any(|d| d.receivable);
    let today = jiff::ZonedDateTime::now().date();
    let settled: i32 = debts
        .iter()
        .filter(|d| d.balance_ok >= d.balance && d.balance > Money::ZERO)
        .count() as i32;

    window.set_debts_total_due(fmt(total_due).into());
    window.set_debts_total_neg(fmt(total_neg).into());
    window.set_debts_total_owed(fmt(total_owed).into());
    window.set_debts_net(fmt(total_owed - total_due).into());
    window.set_debts_has_receivable(has_receivable);
    window.set_debts_settled(settled);

    let current = MONTHS
        .iter()
        .position(|&m| m == detect_budget_month(state.storage.cfg.month_start))
        .unwrap_or(0);
    let items: Vec<(bool, Money, DebtItem)> = debts
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let ds = debt_stats(&state.storage.data, &d.id);
            let amounts: Vec<SharedString> = debt_month_amounts(&state.storage.data, &d.id)
                .iter()
                .map(|&v| {
                    if v > Money::ZERO {
                        fmt(v).into()
                    } else {
                        SharedString::default()
                    }
                })
                .collect();
            let target = if d.balance_ok > Money::ZERO {
                d.balance_ok
            } else {
                d.balance
            };
            let charges = debt_charges(&state.storage.data, d, current);
            let left = target + charges.total - ds.paid;
            let cleared = ds.paid > Money::ZERO && left <= Money::ZERO;
            let due = parse_due(&d.date).and_then(|text| text.parse().ok());
            let state = invoice_state(cleared, ds.paid, left, due, today);
            let level = if ds.planned > Money::ZERO || cleared {
                2
            } else if d.balance_ok > Money::ZERO {
                1
            } else {
                0
            };
            let item = DebtItem {
                rep: d.rep.clone().into(),
                creditor: d.creditor.clone().into(),
                pursuit: d.pursuit.clone().into(),
                balance: fmt(d.balance).into(),
                balance_ok: fmt(d.balance_ok).into(),
                status: d.status.clone().into(),
                date: d.date.clone().into(),
                receivable: d.receivable,
                card: d.kind == KIND_CREDIT_CARD,
                show_pursuit: d.extras.iter().any(|k| k == "pursuit") || !d.pursuit.is_empty(),
                show_neg: d.extras.iter().any(|k| k == "balance-ok") || d.balance_ok > Money::ZERO,
                rate: d.rate as f32,
                fee: fmt(d.fee).into(),
                show_rate: d.extras.iter().any(|k| k == "rate") || d.rate > 0.0,
                show_fee: d.extras.iter().any(|k| k == "fee") || !d.fee.is_zero(),
                charges: if charges.total > Money::ZERO {
                    fmt(charges.total).into()
                } else {
                    SharedString::default()
                },
                show_status: d.extras.iter().any(|k| k == "status") || !d.status.is_empty(),
                notes: ModelRc::new(VecModel::from(
                    d.notes
                        .iter()
                        .map(|n| NoteItem {
                            label: n.label.clone().into(),
                            value: n.value.clone().into(),
                        })
                        .collect::<Vec<_>>(),
                )),
                key: key_of(&d.id, i).into(),
                planned: fmt(ds.planned).into(),
                paid: fmt(ds.paid).into(),
                left: fmt(left.max(Money::ZERO)).into(),
                level,
                state,
                amounts: ModelRc::new(VecModel::from(amounts)),
            };
            (d.receivable, left.max(Money::ZERO), item)
        })
        .collect();
    let pick = |wanted: &dyn Fn(bool) -> bool| -> ModelRc<DebtItem> {
        let list: Vec<DebtItem> = items
            .iter()
            .filter(|(receivable, _, _)| wanted(*receivable))
            .map(|(_, _, item)| item.clone())
            .collect();
        ModelRc::new(VecModel::from(list))
    };
    window.set_debts_list(pick(&|receivable| mode == Mode::Budget || !receivable));
    window.set_invoices_list(pick(&|receivable| receivable));
    let overdue: Money = items
        .iter()
        .filter(|(receivable, _, item)| *receivable && item.state == INVOICE_OVERDUE)
        .map(|(_, left, _)| *left)
        .sum();
    window.set_invoices_overdue(fmt(overdue).into());
    crate::platform::notify::refresh(&state.storage);
}
