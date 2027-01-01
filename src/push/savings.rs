// oxycash-rs - push/savings.rs
use slint::{ModelRc, VecModel};

use crate::model::{fmt, key_of};
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, SavingsEntry, SavingsRowItem};

pub fn push_savings(window: &AppWindow, state: &AppState) {
    let projects = &state.storage.data.savings.savings;
    let items: Vec<SavingsEntry> = projects
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let has_rows = !p.rows.is_empty();
            let rows_total = p.rows.iter().map(|r| r.saved).sum::<Money>();
            let rows_target = p.rows.iter().map(|r| r.target).sum::<Money>();
            let total = if has_rows { rows_total } else { p.saved };
            let target = if has_rows && rows_target > Money::ZERO {
                rows_target
            } else {
                p.target
            };
            let pct = if target > Money::ZERO {
                ((total.to_f64() / target.to_f64()) * 100.0).min(100.0) as i32
            } else {
                0
            };

            let row_items: Vec<SavingsRowItem> = p
                .rows
                .iter()
                .enumerate()
                .map(|(ri, r)| {
                    let rpct = if r.target > Money::ZERO {
                        ((r.saved.to_f64() / r.target.to_f64()) * 100.0).min(100.0) as i32
                    } else {
                        0
                    };
                    SavingsRowItem {
                        name: r.name.clone().into(),
                        saved: fmt(r.saved).into(),
                        target: fmt(r.target).into(),
                        has_target: r.target > Money::ZERO,
                        percent: rpct,
                        key: key_of(&r.id, ri).into(),
                    }
                })
                .collect();

            SavingsEntry {
                label: p.label.clone().into(),
                saved: fmt(total).into(),
                target: fmt(target).into(),
                has_target: target > Money::ZERO,
                percent: pct,
                key: key_of(&p.id, i).into(),
                open: p.open,
                rows: ModelRc::new(VecModel::from(row_items)),
            }
        })
        .collect();
    window.set_savings_list(ModelRc::new(VecModel::from(items)));
}
