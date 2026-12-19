// oxycash-rs - push/debts.rs
use slint::{ModelRc, SharedString, VecModel};

use crate::compute::{debt_month_amounts, debt_stats};
use crate::model::{KIND_CREDIT_CARD, fmt};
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
    let has_receivable = debts.iter().any(|d| d.receivable);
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

    let items: Vec<DebtItem> = debts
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
            let left = target - ds.paid;
            let cleared = ds.paid > Money::ZERO && left <= Money::ZERO;
            let level = if ds.planned > Money::ZERO || cleared {
                2
            } else if d.balance_ok > Money::ZERO {
                1
            } else {
                0
            };
            DebtItem {
                rep: d.rep.clone().into(),
                creditor: d.creditor.clone().into(),
                pursuit: d.pursuit.clone().into(),
                balance: d.balance.to_f32(),
                balance_ok: d.balance_ok.to_f32(),
                status: d.status.clone().into(),
                date: d.date.clone().into(),
                receivable: d.receivable,
                card: d.kind == KIND_CREDIT_CARD,
                show_pursuit: d.extras.iter().any(|k| k == "pursuit") || !d.pursuit.is_empty(),
                show_neg: d.extras.iter().any(|k| k == "balance-ok") || d.balance_ok > Money::ZERO,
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
                idx: i as i32,
                planned: fmt(ds.planned).into(),
                paid: fmt(ds.paid).into(),
                left: fmt(left.max(Money::ZERO)).into(),
                level,
                amounts: ModelRc::new(VecModel::from(amounts)),
            }
        })
        .collect();
    window.set_debts_list(ModelRc::new(VecModel::from(items)));
}
