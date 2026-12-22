use slint::{Global, ModelRc, VecModel};

use crate::compute::debt_stats;
use crate::members::fee_of;
use crate::model::fmt;
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, MemberRow, Members};

pub fn push_members(window: &AppWindow, state: &AppState, exercise: i16) {
    let data = &state.storage.data;
    let rows: Vec<MemberRow> = data
        .members
        .iter()
        .map(|m| MemberRow {
            name: m.name.as_str().into(),
            street: m.street.as_str().into(),
            number: m.number.as_str().into(),
            zip: m.zip.as_str().into(),
            city: m.city.as_str().into(),
            country: m.country.as_str().into(),
            fee: if m.fee.is_zero() {
                "".into()
            } else {
                fmt(m.fee).into()
            },
            // 0 not invoiced, 1 waiting, 2 paid
            state: fee_of(&data.debts, &m.id, exercise).map_or(0, |debt| {
                let paid = debt_stats(data, &debt.id).paid;
                if paid > Money::ZERO && paid >= debt.balance {
                    2
                } else {
                    1
                }
            }),
        })
        .collect();
    Members::get(window).set_rows(ModelRc::new(VecModel::from(rows)));
}
