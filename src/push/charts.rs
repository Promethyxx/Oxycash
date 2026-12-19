// oxycash-rs - push/charts.rs
use std::collections::BTreeMap;

use slint::{Global, ModelRc, SharedString, VecModel};

use crate::compute::compute_summary;
use crate::i18n;
use crate::model::{AppData, MONTHS, fmt, fmt_sign};
use crate::money::Money;
use crate::state::AppState;
use crate::ui_helpers::{color_for, hex_color};
use crate::{AppWindow, CategoryBar, Graphs, MonthBar, PieSlice};

pub fn push_charts(window: &AppWindow, state: &AppState) {
    let data = &state.storage.data;
    let currency = &state.storage.cfg.currency;
    let lang = &state.storage.cfg.lang;

    let mut tot_rev = Money::ZERO;
    let mut tot_paid = Money::ZERO;
    let mut tot_to_pay = Money::ZERO;
    let mut tot_ret = Money::ZERO;
    let mut tot_prev = Money::ZERO;
    let mut tot_balance = Money::ZERO;

    struct RowData {
        rev: Money,
        dep: Money,
        prev: Money,
    }
    let mut rows: Vec<RowData> = Vec::with_capacity(12);

    for &mk in &MONTHS {
        let Some(m) = data.months.get(mk) else {
            rows.push(RowData {
                rev: Money::ZERO,
                dep: Money::ZERO,
                prev: Money::ZERO,
            });
            continue;
        };
        let s = compute_summary(m);

        tot_rev += s.income;
        tot_ret += s.withdrawals;
        tot_paid += s.paid;
        tot_to_pay += s.topay;
        tot_prev += s.forecast;
        tot_balance += s.balance;

        rows.push(RowData {
            rev: s.income,
            dep: s.expenses,
            prev: s.forecast,
        });
    }

    // Summary cards
    window.set_charts_total_income(format!("{} {}", fmt_sign(tot_rev), currency).into());
    window.set_charts_total_paid(format!("{} {}", fmt(tot_paid), currency).into());
    window.set_charts_total_to_pay(format!("{} {}", fmt(tot_to_pay), currency).into());
    window.set_charts_total_withdrawals(format!("{} {}", fmt(tot_ret), currency).into());
    window.set_charts_total_forecast(format!("{} {}", fmt_sign(tot_prev), currency).into());
    window.set_charts_total_balance(format!("{} {}", fmt_sign(tot_balance), currency).into());

    window.set_charts_income_color(color_for(tot_rev));
    window.set_charts_paid_color(hex_color("#85CDCA"));
    window.set_charts_to_pay_color(color_for(Money::ZERO - tot_to_pay));
    window.set_charts_withdrawals_color(hex_color("#F2D388"));
    window.set_charts_forecast_color(color_for(tot_prev));
    window.set_charts_balance_color(color_for(tot_balance));

    // Monthly rows
    let mut r_months: Vec<SharedString> = Vec::with_capacity(12);
    let mut r_incomes: Vec<SharedString> = Vec::with_capacity(12);
    let mut r_expenses: Vec<SharedString> = Vec::with_capacity(12);
    let mut r_forecasts: Vec<SharedString> = Vec::with_capacity(12);
    let mut r_fcols: Vec<slint::Color> = Vec::with_capacity(12);

    let mut cumul = Money::ZERO;
    for (i, rd) in rows.iter().enumerate() {
        cumul += rd.prev;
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
        .map(Money::to_f64)
        .fold(1.0, f64::max);
    let months: Vec<MonthBar> = rows
        .iter()
        .zip(MONTHS)
        .map(|(row, key)| MonthBar {
            label: i18n::tr(lang, &format!("mon_{}", key.to_lowercase())).into(),
            income: (row.rev.to_f64().max(0.0) / peak) as f32,
            expense: (row.dep.to_f64().max(0.0) / peak) as f32,
        })
        .collect();
    graphs.set_months(ModelRc::new(VecModel::from(months)));

    let totals = category_totals(data);
    let largest = totals.first().map_or(1.0, |(_, total)| total.to_f64());
    let categories: Vec<CategoryBar> = totals
        .into_iter()
        .map(|(name, total)| CategoryBar {
            label: if name.is_empty() {
                i18n::tr(lang, "det_none").into()
            } else {
                name.into()
            },
            amount: format!("{} {}", fmt(total), currency).into(),
            share: (total.to_f64() / largest) as f32,
        })
        .collect();
    graphs.set_categories(ModelRc::new(VecModel::from(categories)));

    let stats: Vec<CategoryStat> = category_stats(data)
        .into_iter()
        .filter(|s| s.total > Money::ZERO)
        .collect();
    let mut by_total: Vec<&CategoryStat> = stats.iter().collect();
    by_total.sort_by_key(|a| std::cmp::Reverse(a.total));
    let expense_parts = by_total
        .into_iter()
        .map(|s| {
            let color = category_color(data, &s.id);
            (category_label(lang, &s.name), s.total, color)
        })
        .collect();
    graphs.set_slices(pie_slices(expense_parts, currency));

    let income_parts = income_totals(data)
        .into_iter()
        .enumerate()
        .map(|(i, (name, total))| (category_label(lang, &name), total, palette_color(i)))
        .collect();
    graphs.set_income_slices(pie_slices(income_parts, currency));
}

/// The share of each total in hundredths of a percent, adding up to exactly 100.
pub(super) fn percent_labels(totals: &[Money]) -> Vec<String> {
    let grand: f64 = totals.iter().map(|t| t.to_f64()).sum();
    if grand <= 0.0 {
        return vec!["0.00%".to_string(); totals.len()];
    }
    let exact: Vec<f64> = totals
        .iter()
        .map(|t| t.to_f64() / grand * 10_000.0)
        .collect();
    let mut units: Vec<i64> = exact.iter().map(|e| e.floor() as i64).collect();
    let mut missing = 10_000 - units.iter().sum::<i64>();
    let mut order: Vec<usize> = (0..exact.len()).collect();
    order.sort_by(|&a, &b| (exact[b].fract()).total_cmp(&exact[a].fract()));
    for i in order {
        if missing <= 0 {
            break;
        }
        units[i] += 1;
        missing -= 1;
    }
    units
        .iter()
        .map(|u| format!("{}.{:02}%", u / 100, u % 100))
        .collect()
}

/// The slices of a pie, drawn in the order given.
fn pie_slices(parts: Vec<(String, Money, slint::Color)>, currency: &str) -> ModelRc<PieSlice> {
    let grand: Money = parts.iter().map(|(_, total, _)| *total).sum();
    let totals: Vec<Money> = parts.iter().map(|(_, total, _)| *total).collect();
    let labels = percent_labels(&totals);
    let mut start = 0.0_f64;
    let slices: Vec<PieSlice> = parts
        .into_iter()
        .zip(labels)
        .map(|((label, total, color), percent)| {
            let share = total.to_f64() / grand.to_f64();
            let path = pie_path(start, share);
            start += share;
            PieSlice {
                label: label.into(),
                amount: format!("{} {}", fmt(total), currency).into(),
                percent: percent.into(),
                color,
                path: path.into(),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(slices))
}

/// Income of the year per category, or per line name when it has none, the largest first.
fn income_totals(data: &AppData) -> Vec<(String, Money)> {
    let mut by_name: BTreeMap<&str, Money> = BTreeMap::new();
    for line in data.months.values().flat_map(|m| &m.income) {
        let name = match data.category_name(data.line_category(line)) {
            "" => line.name.as_str(),
            category => category,
        };
        *by_name.entry(name).or_default() += line.budget_total().max(line.paid());
    }
    let mut totals: Vec<(String, Money)> = by_name
        .into_iter()
        .filter(|(_, total)| *total > Money::ZERO)
        .map(|(name, total)| (name.to_string(), total))
        .collect();
    totals.sort_by_key(|a| std::cmp::Reverse(a.1));
    totals
}

pub(super) struct CategoryStat {
    pub id: String,
    pub name: String,
    pub locked: bool,
    pub total: Money,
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
    let mut by_id: BTreeMap<&str, (Money, usize)> = BTreeMap::new();
    for line in data
        .months
        .values()
        .flat_map(|m| m.fixed.iter().chain(&m.variables))
    {
        let spent = line.budget_total().max(line.paid());
        if spent.is_zero() {
            continue;
        }
        let id = data.line_category(line);
        let id = if data.categories.iter().any(|c| c.id == id) {
            id
        } else {
            ""
        };
        let entry = by_id.entry(id).or_default();
        entry.0 += spent;
        entry.1 += 1;
    }
    let mut stats: Vec<CategoryStat> = data
        .categories
        .iter()
        .map(|category| {
            let (total, count) = by_id.remove(category.id.as_str()).unwrap_or_default();
            CategoryStat {
                id: category.id.clone(),
                name: category.name.clone(),
                locked: category.locked(),
                total,
                count,
            }
        })
        .collect();
    stats.extend(by_id.into_iter().map(|(id, (total, count))| CategoryStat {
        id: id.to_string(),
        name: String::new(),
        locked: false,
        total,
        count,
    }));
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

pub(super) fn category_color(data: &AppData, id: &str) -> slint::Color {
    data.categories
        .iter()
        .position(|c| c.id == id)
        .map_or(slint::Color::from_rgb_u8(0x8A, 0x86, 0x80), palette_color)
}

fn palette_color(index: usize) -> slint::Color {
    let (r, g, b) = CATEGORY_COLORS[index % CATEGORY_COLORS.len()];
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
fn category_totals(data: &AppData) -> Vec<(String, Money)> {
    let mut totals: Vec<(String, Money)> = category_stats(data)
        .into_iter()
        .filter(|s| s.total > Money::ZERO)
        .map(|s| (s.name, s.total))
        .collect();
    totals.sort_by_key(|a| std::cmp::Reverse(a.1));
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
        let food = data.categories[0].id.clone();
        let line = |category: &str, bank: f64| Line {
            bank: bank.into(),
            category: category.into(),
            ..Line::new("bill")
        };
        data.months.insert(
            "JAN".into(),
            Month {
                variables: vec![line(&food, 30.0), line(&food, 20.0), line("", 10.0)],
                ..Default::default()
            },
        );
        let stats = category_stats(&data);
        let rows: Vec<_> = stats
            .iter()
            .map(|s| (s.name.as_str(), s.total.to_f64(), s.count))
            .collect();
        assert_eq!(rows, [("food", 50.0, 2), ("home", 0.0, 0), ("", 10.0, 1)]);
    }

    #[test]
    fn income_is_grouped_by_category_then_by_name() {
        let mut data = AppData::new_empty();
        data.categories = vec!["home".into()];
        let home = data.categories[0].id.clone();
        let line = |name: &str, category: &str, bank: f64| Line {
            bank: bank.into(),
            category: category.into(),
            ..Line::new(name)
        };
        data.months.insert(
            "JAN".into(),
            Month {
                income: vec![
                    line("salary", "", 100.0),
                    line("rent", &home, 20.0),
                    line("parking", &home, 10.0),
                    line("empty", "", 0.0),
                ],
                ..Default::default()
            },
        );
        let rows: Vec<_> = income_totals(&data)
            .into_iter()
            .map(|(name, total)| (name, total.to_f64()))
            .collect();
        assert_eq!(rows, [("salary".into(), 100.0), ("home".into(), 30.0)]);
    }

    #[test]
    fn percentages_add_up_to_exactly_one_hundred() {
        let totals: Vec<Money> = [536.0, 208.0, 60.0, 60.0, 41.0, 36.0, 36.0, 17.0, 6.0, 2.0]
            .into_iter()
            .map(Money::from)
            .collect();
        let labels = percent_labels(&totals);
        let sum: f64 = labels
            .iter()
            .filter_map(|l| l.trim_end_matches('%').parse::<f64>().ok())
            .sum();
        assert!((sum - 100.0).abs() < 1e-9, "{labels:?}");
        assert_eq!(percent_labels(&[Money::ZERO]), ["0.00%"]);
    }

    #[test]
    fn a_single_slice_is_a_full_circle() {
        assert!(pie_path(0.0, 1.0).contains("A 50 50 0 1 1 50 100"));
        assert!(pie_path(0.0, 0.25).starts_with("M 50 50 L 50.000 0.000 A 50 50 0 0 1"));
    }
}
