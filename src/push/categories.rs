// oxycash-rs - push/categories.rs
use slint::{Global, ModelRc, VecModel};

use super::charts::{category_color, category_label, category_stats, percent_labels};
use crate::model::fmt;
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, CategoryRow, Graphs};

pub fn push_categories(window: &AppWindow, state: &AppState) {
    let data = &state.storage.data;
    let currency = &state.storage.cfg.currency;
    let lang = &state.storage.cfg.lang;

    let stats: Vec<_> = category_stats(data)
        .into_iter()
        .filter(|s| !s.name.is_empty() || s.total > Money::ZERO)
        .collect();
    let totals: Vec<Money> = stats.iter().map(|s| s.total).collect();
    let percents = percent_labels(&totals);
    let rows: Vec<CategoryRow> = stats
        .iter()
        .zip(percents)
        .map(|(s, percent)| {
            let budget = data
                .categories
                .iter()
                .find(|c| c.id == s.id && !c.budget.is_zero())
                .map(|c| c.budget);
            CategoryRow {
                id: s.id.clone().into(),
                name: s.name.clone().into(),
                label: category_label(lang, &s.name).into(),
                amount: format!("{} {}", fmt(s.total), currency).into(),
                percent: percent.into(),
                count: i32::try_from(s.count).unwrap_or(i32::MAX),
                color: category_color(data, &s.id),
                locked: s.locked,
                removable: !s.id.is_empty() && !s.locked,
                budget: budget
                    .map_or_else(String::new, |b| fmt(b).to_string())
                    .into(),
                left: budget
                    .map_or_else(String::new, |b| {
                        format!("{} {}", fmt(b - s.total), currency)
                    })
                    .into(),
                over: budget.is_some_and(|b| s.total > b),
            }
        })
        .collect();
    Graphs::get(window).set_category_rows(ModelRc::new(VecModel::from(rows)));
}
