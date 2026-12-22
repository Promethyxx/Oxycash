// oxycash-rs - push/rebates.rs
use crate::model::Section;
use slint::{Global, ModelRc, SharedString, VecModel};

use crate::i18n::tr;
use crate::model::{AppData, MONTHS, fmt};
use crate::rebates::BILLS;
use crate::state::AppState;
use crate::{AppWindow, RebateRow, Rebates};

/// Choices of the frequency list, in months. 12 is a single month.
pub const FREQUENCIES: [u32; 5] = [1, 2, 3, 6, 12];

/// The (section, name) of every line a rebate can apply to, by name.
pub fn bills(data: &AppData) -> Vec<(Section, String)> {
    let mut found: Vec<(Section, String)> = data
        .months
        .values()
        .flat_map(|month| {
            BILLS.into_iter().flat_map(|section| {
                month
                    .section(section)
                    .iter()
                    .filter(|line| line.debt_id.is_none())
                    .map(move |line| (section, line.name.clone()))
            })
        })
        .collect();
    found.sort_by_key(|(section, name)| (name.to_lowercase(), section.key()));
    found.dedup();
    found
}

pub fn push_rebates(window: &AppWindow, state: &AppState) {
    let data = &state.storage.data;
    let cfg = &state.storage.cfg;
    let rows: Vec<RebateRow> = data
        .rebates
        .iter()
        .enumerate()
        .map(|(idx, rule)| {
            let freq = FREQUENCIES
                .iter()
                .position(|&f| f == rule.freq)
                .unwrap_or(0);
            let start = MONTHS.iter().position(|&m| m == rule.start).unwrap_or(0);
            let unit = if rule.percent { "%" } else { &cfg.currency };
            let kind = if rule.refund {
                "reb_refund"
            } else {
                "reb_discount"
            };
            let every = format!("rec_every_{}", FREQUENCIES[freq]);
            let month = MONTHS[start].to_lowercase();
            RebateRow {
                title: format!("{}  {} {unit}", rule.name, fmt(rule.value.into())).into(),
                detail: format!(
                    "{} · {} · {}",
                    tr(&cfg.lang, kind),
                    tr(&cfg.lang, &every),
                    tr(&cfg.lang, &month)
                )
                .into(),
                name: rule.name.clone().into(),
                value: fmt(rule.value.into()).into(),
                refund: rule.refund,
                percent: rule.percent,
                freq: freq as i32,
                start: start as i32,
                idx: idx as i32,
            }
        })
        .collect();
    let names: Vec<SharedString> = bills(data).into_iter().map(|(_, n)| n.into()).collect();
    let global = Rebates::get(window);
    global.set_rows(ModelRc::new(VecModel::from(rows)));
    global.set_bills(ModelRc::new(VecModel::from(names)));
}
