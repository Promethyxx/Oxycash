// oxycash-rs - push/charts.rs
use std::collections::BTreeMap;

use slint::{Global, ModelRc, SharedString, VecModel};

use crate::compute::compute_summary;
use crate::i18n;
use crate::model::{AppData, MONTHS, fmt, fmt_sign};
use crate::money::{amount, cents, round2};
use crate::state::AppState;
use crate::ui_helpers::{color_for, hex_color};
use crate::{AppWindow, CategoryBar, Graphs, MonthBar, PieSlice};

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

    let stats: Vec<CategoryStat> = category_stats(data)
        .into_iter()
        .filter(|s| s.total > 0.0)
        .collect();
    let grand: f64 = stats.iter().map(|s| s.total).sum();
    let mut by_total: Vec<&CategoryStat> = stats.iter().collect();
    by_total.sort_by(|a, b| b.total.total_cmp(&a.total));
    let mut start = 0.0_f64;
    let slices: Vec<PieSlice> = by_total
        .into_iter()
        .map(|s| {
            let share = s.total / grand;
            let path = pie_path(start, share);
            start += share;
            PieSlice {
                label: category_label(lang, &s.name).into(),
                amount: format!("{} {}", fmt(s.total), currency).into(),
                percent: format!("{:.1}%", share * 100.0).into(),
                color: category_color(data, &s.name),
                path: path.into(),
            }
        })
        .collect();
    graphs.set_slices(ModelRc::new(VecModel::from(slices)));
}

pub(super) struct CategoryStat {
    pub name: String,
    pub total: f64,
    pub count: usize,
}

pub(super) fn category_label(lang: &str, name: &str) -> String {
    if name.is_empty() {
        i18n::tr(lang, "det_none")
    } else {
        name.to_string()
    }
}

/// Fixed and variable expenses of the year per category: every known category, then the uncategorized ones.
pub(super) fn category_stats(data: &AppData) -> Vec<CategoryStat> {
    let mut by_name: BTreeMap<&str, (i64, usize)> = BTreeMap::new();
    for line in data
        .months
        .values()
        .flat_map(|m| m.fixed.iter().chain(&m.variables))
    {
        let spent = line.budget_total().max(line.paid());
        if cents(spent) == 0 {
            continue;
        }
        let entry = by_name.entry(line.category.as_str()).or_default();
        entry.0 += cents(spent);
        entry.1 += 1;
    }
    let mut stats: Vec<CategoryStat> = data
        .categories
        .iter()
        .map(|name| {
            let (total, count) = by_name.remove(name.as_str()).unwrap_or_default();
            CategoryStat {
                name: name.clone(),
                total: amount(total),
                count,
            }
        })
        .collect();
    stats.extend(
        by_name
            .into_iter()
            .map(|(name, (total, count))| CategoryStat {
                name: name.to_string(),
                total: amount(total),
                count,
            }),
    );
    stats
}

const CATEGORY_COLORS: [(u8, u8, u8); 10] = [
    (0xE8, 0xA8, 0x7C),
    (0x85, 0xCD, 0xCA),
    (0x7B, 0xC4, 0x7F),
    (0x6F, 0xA8, 0xDC),
    (0xB7, 0x94, 0xD6),
    (0xF2, 0xD3, 0x88),
    (0xE0, 0x55, 0x55),
    (0xC7, 0xB1, 0x98),
    (0xC2, 0x6D, 0x9B),
    (0x8F, 0xB8, 0xA8),
];

pub(super) fn category_color(data: &AppData, name: &str) -> slint::Color {
    let (r, g, b) = data
        .categories
        .iter()
        .position(|c| c == name)
        .map_or((0x8A, 0x86, 0x80), |i| {
            CATEGORY_COLORS[i % CATEGORY_COLORS.len()]
        });
    slint::Color::from_rgb_u8(r, g, b)
}

/// SVG path of a pie slice in a 100x100 box, `start` and `share` being fractions of a turn.
fn pie_path(start: f64, share: f64) -> String {
    if share >= 0.9999 {
        return "M 50 0 A 50 50 0 1 1 50 100 A 50 50 0 1 1 50 0 Z".to_string();
    }
    let point = |turn: f64| {
        let angle = turn * std::f64::consts::TAU - std::f64::consts::FRAC_PI_2;
        (50.0 + 50.0 * angle.cos(), 50.0 + 50.0 * angle.sin())
    };
    let (x1, y1) = point(start);
    let (x2, y2) = point(start + share);
    let large = u8::from(share > 0.5);
    format!("M 50 50 L {x1:.3} {y1:.3} A 50 50 0 {large} 1 {x2:.3} {y2:.3} Z")
}

/// Expenses of the year per category, the largest first.
fn category_totals(data: &AppData) -> Vec<(String, f64)> {
    let mut totals: Vec<(String, f64)> = category_stats(data)
        .into_iter()
        .filter(|s| s.total > 0.0)
        .map(|s| (s.name, s.total))
        .collect();
    totals.sort_by(|a, b| b.1.total_cmp(&a.1));
    totals
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Line, Month};

    #[test]
    fn stats_list_every_category_and_the_uncategorized_spending() {
        let mut data = AppData::new_empty();
        data.categories = vec!["food".into(), "home".into()];
        let line = |category: &str, bank: f64| Line {
            bank,
            category: category.into(),
            ..Line::new("bill")
        };
        data.months.insert(
            "JAN".into(),
            Month {
                variables: vec![line("food", 30.0), line("food", 20.0), line("", 10.0)],
                ..Default::default()
            },
        );
        let stats = category_stats(&data);
        let rows: Vec<_> = stats
            .iter()
            .map(|s| (s.name.as_str(), s.total, s.count))
            .collect();
        assert_eq!(rows, [("food", 50.0, 2), ("home", 0.0, 0), ("", 10.0, 1)]);
    }

    #[test]
    fn a_single_slice_is_a_full_circle() {
        assert!(pie_path(0.0, 1.0).contains("A 50 50 0 1 1 50 100"));
        assert!(pie_path(0.0, 0.25).starts_with("M 50 50 L 50.000 0.000 A 50 50 0 0 1"));
    }
}
