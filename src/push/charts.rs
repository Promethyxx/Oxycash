// oxycash-rs - push/charts.rs
use std::collections::BTreeMap;

use slint::{Global, ModelRc, SharedString, VecModel};

use crate::compute::compute_summary;
use crate::i18n;
use crate::model::{AppData, MONTHS, fmt, fmt_sign};
use crate::money::{amount, cents, round2};
use crate::state::AppState;
use crate::ui_helpers::{color_for, hex_color};
use crate::{AppWindow, CategoryBar, Graphs, MonthBar};

pub fn push_charts(window: &AppWindow, state: &AppState) {
    let data = &state.storage.data;
    let currency = &state.storage.cfg.currency;
    let lang = &state.storage.cfg.lang;

    let mut tot_rev = 0;
    let mut tot_paid = 0;
    let mut tot_to_pay = 0;
    let mut tot_ret = 0;
    let mut tot_prev = 0;
    let mut tot_balance = 0;

    struct RowData {
        rev: f64,
        dep: f64,
        prev: f64,
    }
    let mut rows: Vec<RowData> = Vec::with_capacity(12);

    for &mk in &MONTHS {
        let Some(m) = data.months.get(mk) else {
            rows.push(RowData {
                rev: 0.0,
                dep: 0.0,
                prev: 0.0,
            });
            continue;
        };
        let s = compute_summary(m);

        tot_rev += cents(s.income);
        tot_ret += cents(s.withdrawals);
        tot_paid += cents(s.paid);
        tot_to_pay += cents(s.topay);
        tot_prev += cents(s.forecast);
        tot_balance += cents(s.balance);

        rows.push(RowData {
            rev: s.income,
            dep: s.expenses,
            prev: s.forecast,
        });
    }

    let tot_rev = amount(tot_rev);
    let tot_paid = amount(tot_paid);
    let tot_to_pay = amount(tot_to_pay);
    let tot_ret = amount(tot_ret);
    let tot_prev = amount(tot_prev);
    let tot_balance = amount(tot_balance);

    // Summary cards
    window.set_charts_total_income(format!("{} {}", fmt_sign(tot_rev), currency).into());
    window.set_charts_total_paid(format!("{} {}", fmt(tot_paid), currency).into());
    window.set_charts_total_to_pay(format!("{} {}", fmt(tot_to_pay), currency).into());
    window.set_charts_total_withdrawals(format!("{} {}", fmt(tot_ret), currency).into());
    window.set_charts_total_forecast(format!("{} {}", fmt_sign(tot_prev), currency).into());
    window.set_charts_total_balance(format!("{} {}", fmt_sign(tot_balance), currency).into());

    window.set_charts_income_color(color_for(tot_rev));
    window.set_charts_paid_color(hex_color("#85CDCA"));
    window.set_charts_to_pay_color(color_for(-tot_to_pay));
    window.set_charts_withdrawals_color(hex_color("#F2D388"));
    window.set_charts_forecast_color(color_for(tot_prev));
    window.set_charts_balance_color(color_for(tot_balance));

    // Monthly rows
    let mut r_months: Vec<SharedString> = Vec::with_capacity(12);
    let mut r_incomes: Vec<SharedString> = Vec::with_capacity(12);
    let mut r_expenses: Vec<SharedString> = Vec::with_capacity(12);
    let mut r_forecasts: Vec<SharedString> = Vec::with_capacity(12);
    let mut r_fcols: Vec<slint::Color> = Vec::with_capacity(12);

    let mut cumul = 0.0_f64;
    for (i, rd) in rows.iter().enumerate() {
        cumul = round2(cumul + rd.prev);
        r_months.push(i18n::tr(lang, &format!("mon_{}", MONTHS[i].to_lowercase())).into());
        r_incomes.push(fmt(rd.rev).into());
        r_expenses.push(fmt(rd.dep).into());
        r_forecasts.push(fmt_sign(rd.prev).into());
        r_fcols.push(color_for(rd.prev));
    }

    window.set_charts_row_months(ModelRc::new(VecModel::from(r_months)));
    window.set_charts_row_incomes(ModelRc::new(VecModel::from(r_incomes)));
    window.set_charts_row_expenses(ModelRc::new(VecModel::from(r_expenses)));
    window.set_charts_row_forecasts(ModelRc::new(VecModel::from(r_forecasts)));
    window.set_charts_row_forecast_colors(ModelRc::new(VecModel::from(r_fcols)));

    window.set_charts_annual_cumul(fmt_sign(cumul).into());
    window.set_charts_annual_cumul_color(color_for(cumul));

    let graphs = Graphs::get(window);
    let peak = rows
        .iter()
        .flat_map(|r| [r.rev, r.dep])
        .fold(1.0_f64, f64::max);
    let months: Vec<MonthBar> = rows
        .iter()
        .zip(MONTHS)
        .map(|(row, key)| MonthBar {
            label: i18n::tr(lang, &format!("mon_{}", key.to_lowercase())).into(),
            income: (row.rev.max(0.0) / peak) as f32,
            expense: (row.dep.max(0.0) / peak) as f32,
        })
        .collect();
    graphs.set_months(ModelRc::new(VecModel::from(months)));

    let totals = category_totals(data);
    let largest = totals.first().map_or(1.0, |(_, total)| *total);
    let categories: Vec<CategoryBar> = totals
        .into_iter()
        .map(|(name, total)| CategoryBar {
            label: if name.is_empty() {
                i18n::tr(lang, "det_none").into()
            } else {
                name.into()
            },
            amount: format!("{} {}", fmt(total), currency).into(),
            share: (total / largest) as f32,
        })
        .collect();
    graphs.set_categories(ModelRc::new(VecModel::from(categories)));
}

/// Fixed and variable expenses of the year per category, the largest first.
fn category_totals(data: &AppData) -> Vec<(String, f64)> {
    let mut cents_by_name: BTreeMap<&str, i64> = BTreeMap::new();
    for line in data
        .months
        .values()
        .flat_map(|m| m.fixed.iter().chain(&m.variables))
    {
        let spent = line.budget_total().max(line.paid());
        *cents_by_name.entry(line.category.as_str()).or_default() += cents(spent);
    }
    let mut totals: Vec<(String, f64)> = cents_by_name
        .into_iter()
        .filter(|(_, total)| *total > 0)
        .map(|(name, total)| (name.to_string(), amount(total)))
        .collect();
    totals.sort_by(|a, b| b.1.total_cmp(&a.1));
    totals
}
