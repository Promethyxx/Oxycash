// oxycash-rs - callbacks_rebates.rs
// Callbacks: add, change and delete discounts and refunds.
use slint::{ComponentHandle, Global};

use crate::compute::sync_expenses_from_months;
use crate::model::{MONTHS, Rebate};
use crate::push::{FREQUENCIES, bills, push_month, push_rebates};
use crate::state::{Shared, lock};
use crate::{AppWindow, Rebates};

pub fn register(window: &AppWindow, state: &Shared) {
    {
        let state = state.clone();
        let weak = window.as_weak();
        Rebates::get(window).on_save(move |row, refund, bill, value, percent, freq, start| {
            let Some(w) = weak.upgrade() else { return };
            let mut st = lock(&state);
            let value = value
                .replace(['\'', ' '], "")
                .replace(',', ".")
                .parse::<f64>()
                .unwrap_or(0.0);
            let existing = usize::try_from(row)
                .ok()
                .and_then(|i| st.storage.data.rebates.get(i).cloned());
            let target = usize::try_from(bill)
                .ok()
                .and_then(|i| bills(&st.storage.data).get(i).cloned())
                .or_else(|| {
                    existing
                        .as_ref()
                        .map(|r| (r.section.clone(), r.name.clone()))
                });
            let Some((section, name)) = target else {
                return;
            };
            if value <= 0.0 {
                return;
            }
            let rule = Rebate {
                id: existing.map(|r| r.id).unwrap_or_default(),
                name,
                section,
                refund,
                value,
                percent,
                freq: FREQUENCIES
                    .get(freq as usize)
                    .copied()
                    .unwrap_or(FREQUENCIES[0]),
                start: MONTHS.get(start as usize).unwrap_or(&MONTHS[0]).to_string(),
            };
            match usize::try_from(row)
                .ok()
                .and_then(|i| st.storage.data.rebates.get_mut(i))
            {
                Some(slot) => *slot = rule,
                None => st.storage.data.rebates.push(rule),
            }
            st.storage.save();
            sync_expenses_from_months(&mut st);
            push_rebates(&w, &st);
            push_month(&w, &st);
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        Rebates::get(window).on_delete(move |row| {
            let Some(w) = weak.upgrade() else { return };
            let mut st = lock(&state);
            let row = row as usize;
            if row >= st.storage.data.rebates.len() {
                return;
            }
            st.storage.data.rebates.remove(row);
            st.storage.save();
            sync_expenses_from_months(&mut st);
            push_rebates(&w, &st);
            push_month(&w, &st);
        });
    }
}
