// oxycash-rs - push/projection.rs
use slint::{ModelRc, VecModel};

use crate::i18n;
use crate::model::fmt;
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, ProjBracket, ProjBracketCell, ProjColumn};

/// Default columns are stored under fixed names and translated on screen.
fn column_label(name: &str, lang: &str) -> String {
    let key = match name {
        "Salaire" => "proj_salary",
        "Loyer" => "proj_rent",
        "Assurance" => "proj_insurance",
        "Frais min." => "proj_min_costs",
        "Tax/mo" => "proj_tax",
        "Subside" => "proj_subsidy",
        _ => return name.to_string(),
    };
    i18n::tr(lang, key)
}

pub fn push_projection(window: &AppWindow, state: &AppState) {
    let vc = &state.storage.data.projection;

    let cols: Vec<ProjColumn> = vc
        .columns
        .iter()
        .enumerate()
        .map(|(i, c)| ProjColumn {
            name: column_label(&c.name, &state.storage.cfg.lang).into(),
            is_income: c.is_income,
            delta_type: c.delta_type.clone().into(),
            value: fmt(c.value).into(),
            step: fmt(c.delta_val.into()).into(),
            idx: i as i32,
        })
        .collect();
    window.set_proj_columns(ModelRc::new(VecModel::from(cols)));

    let pals: Vec<ProjBracket> = vc
        .brackets
        .iter()
        .enumerate()
        .map(|(pi, p)| {
            let cells: Vec<ProjBracketCell> = p
                .values
                .iter()
                .map(|&v| ProjBracketCell {
                    value: fmt(v).into(),
                })
                .collect();
            let balance: Money = vc
                .columns
                .iter()
                .enumerate()
                .map(|(ci, c)| {
                    let v = p.values.get(ci).copied().unwrap_or_default();
                    if c.is_income { v } else { Money::ZERO - v }
                })
                .sum();
            ProjBracket {
                cells: ModelRc::new(VecModel::from(cells)),
                balance: fmt(balance).into(),
                negative: balance < Money::ZERO,
                idx: pi as i32,
            }
        })
        .collect();
    window.set_proj_brackets(ModelRc::new(VecModel::from(pals)));
    window.set_proj_n_brackets(vc.n_brackets as i32);
}
