// oxycash-rs - push/debts.rs
use slint::{ModelRc, SharedString, VecModel};

use crate::compute::{debt_month_amounts, debt_stats};
use crate::model::fmt;
use crate::money::{self, round2};
use crate::state::AppState;
use crate::{AppWindow, DebtItem, NoteItem};

pub fn push_debts(window: &AppWindow, state: &AppState) {
    let debts = &state.storage.data.debts;

    let total_due = money::sum(debts.iter().filter(|d| !d.receivable).map(|d| d.balance));
    let total_neg = money::sum(debts.iter().filter(|d| !d.receivable).map(|d| d.balance_ok));
    let total_owed = money::sum(debts.iter().filter(|d| d.receivable).map(|d| d.balance));
    let has_receivable = debts.iter().any(|d| d.receivable);
    let settled: i32 = debts
        .iter()
        .filter(|d| d.balance_ok >= d.balance && d.balance > 0.0)
        .count() as i32;

    window.set_debts_total_due(fmt(total_due).into());
    window.set_debts_total_neg(fmt(total_neg).into());
    window.set_debts_total_owed(fmt(total_owed).into());
    window.set_debts_net(fmt(round2(total_owed - total_due)).into());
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
                    if v > 0.004 {
                        fmt(v).into()
                    } else {
                        SharedString::default()
                    }
                })
                .collect();
            let target = if d.balance_ok > 0.0 {
                d.balance_ok
            } else {
                d.balance
            };
            let left = round2(target - ds.paid);
            let cleared = ds.paid > 0.0 && left <= 0.005;
            let level = if ds.planned > 0.0 || cleared {
                2
            } else if d.balance_ok > 0.0 {
                1
            } else {
                0
            };
            DebtItem {
                rep: d.rep.clone().into(),
                creditor: d.creditor.clone().into(),
                pursuit: d.pursuit.clone().into(),
                balance: d.balance as f32,
                balance_ok: d.balance_ok as f32,
                status: d.status.clone().into(),
                date: d.date.clone().into(),
                receivable: d.receivable,
                show_pursuit: d.extras.iter().any(|k| k == "pursuit") || !d.pursuit.is_empty(),
                show_neg: d.extras.iter().any(|k| k == "balance-ok") || d.balance_ok > 0.0,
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
                left: fmt(left.max(0.0)).into(),
                level,
                amounts: ModelRc::new(VecModel::from(amounts)),
            }
        })
        .collect();
    window.set_debts_list(ModelRc::new(VecModel::from(items)));
}
