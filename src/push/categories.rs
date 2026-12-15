// oxycash-rs - push/categories.rs
use slint::{Global, ModelRc, VecModel};

use super::charts::{category_color, category_label, category_stats};
use crate::model::fmt;
use crate::state::AppState;
use crate::{AppWindow, CategoryRow, Graphs};

pub fn push_categories(window: &AppWindow, state: &AppState) {
    let data = &state.storage.data;
    let currency = &state.storage.cfg.currency;
    let lang = &state.storage.cfg.lang;

    let stats: Vec<_> = category_stats(data)
        .into_iter()
        .filter(|s| !s.name.is_empty() || s.total > 0.0)
        .collect();
    let grand: f64 = stats.iter().map(|s| s.total).sum();
    let rows: Vec<CategoryRow> = stats
        .iter()
        .map(|s| CategoryRow {
            name: s.name.clone().into(),
            label: category_label(lang, &s.name).into(),
            amount: format!("{} {}", fmt(s.total), currency).into(),
            percent: if grand > 0.0 {
                format!("{:.1}%", s.total / grand * 100.0)
            } else {
                "0.0%".to_string()
            }
            .into(),
            count: i32::try_from(s.count).unwrap_or(i32::MAX),
            color: category_color(data, &s.name),
            removable: !s.name.is_empty(),
        })
        .collect();
    Graphs::get(window).set_category_rows(ModelRc::new(VecModel::from(rows)));
}
