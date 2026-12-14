// oxycash-rs - push.rs
// push_* functions: transfer AppState data into Slint window properties.
use std::collections::BTreeMap;

use slint::{Global, ModelRc, SharedString, VecModel};

use crate::compute::{compute_summary, debt_month_amounts, debt_stats};
use crate::i18n::{self, tr};
use crate::model::{AppData, ExpenseEntry, Line, MONTHS, fmt, fmt_sign};
use crate::money::{self, amount, cents, round2};
use crate::rebates::BILLS;
use crate::reminders;
use crate::state::AppState;
use crate::ui_helpers::{
    color_for, hex_color, make_bool_model, make_line_items, make_payment_items,
};
use crate::years;
use crate::{
    AppLock, AppWindow, CategoryBar, Choice, DebtItem, Details, ExpenseLine, ExpenseSection,
    Graphs, I18n, MonthBar, ProfileItem, ProjBracket, ProjBracketCell, ProjColumn, RebateRow,
    Rebates, RegisterEntry, ReminderItem, SavingsEntry, SavingsRowItem,
};
use crate::{callbacks_cloud, nextcloud};

// ── Android widget ────────────────────────────────────────────────────────────

#[cfg(target_os = "android")]
fn push_widget(state: &AppState) -> Result<(), String> {
    // The widget keeps its figures while the data is locked
    if crate::crypt::locked() {
        return Ok(());
    }
    let key = crate::model::detect_budget_month();
    let Some(m) = state.storage.data.months.get(key) else {
        return Err(format!("month {key} not found"));
    };
    let s = compute_summary(m);
    let tr = i18n::get_translations(&state.storage.cfg.lang);
    let t = |k: &str| tr.get(k).copied().unwrap_or("").to_string();
    let total_color = if s.balance > 0.01 {
        0xFF7BC47F
    } else if s.balance < -0.01 {
        0xFFE05555
    } else {
        0xFFE8E4DE
    };
    crate::widget::update(crate::widget::WidgetData {
        title: format!("{} · {}", t("card_balance"), t(&key.to_lowercase())),
        bank_label: t("col_bank"),
        bank: fmt(s.balance_b),
        cash_label: t("col_cash"),
        cash: fmt(s.balance_c),
        total_label: t("col_total"),
        total: format!("{} {}", fmt_sign(s.balance), state.storage.cfg.currency),
        total_color,
    })
}

// ── Month view ────────────────────────────────────────────────────────────────

/// Choices of the frequency list, in months. 12 is a single month.
pub const FREQUENCIES: [u32; 5] = [1, 2, 3, 6, 12];

/// The (section, name) of every line a rebate can apply to, by name.
pub fn bills(data: &AppData) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = data
        .months
        .values()
        .flat_map(|month| {
            BILLS.iter().flat_map(|section| {
                month
                    .section(section)
                    .iter()
                    .filter(|line| line.debt_id.is_none())
                    .map(|line| (section.to_string(), line.name.clone()))
            })
        })
        .collect();
    found.sort_by_key(|(section, name)| (name.to_lowercase(), section.clone()));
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
                title: format!("{}  {} {unit}", rule.name, fmt(rule.value)).into(),
                detail: format!(
                    "{} · {} · {}",
                    tr(&cfg.lang, kind),
                    tr(&cfg.lang, &every),
                    tr(&cfg.lang, &month)
                )
                .into(),
                name: rule.name.clone().into(),
                value: fmt(rule.value).into(),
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

pub fn push_month(window: &AppWindow, state: &AppState) {
    #[cfg(target_os = "android")]
    let _ = push_widget(state);

    let Some(m) = state.month() else { return };

    // Summary cards
    let s = compute_summary(m);
    window.set_sum_income(fmt_sign(s.income).into());
    window.set_sum_income_b(fmt(s.income_b).into());
    window.set_sum_income_c(fmt(s.income_c).into());
    window.set_sum_income_col(color_for(s.income));
    window.set_sum_paid(fmt(s.paid).into());
    window.set_sum_paid_b(fmt(s.paid_b).into());
    window.set_sum_paid_c(fmt(s.paid_c).into());
    window.set_sum_topay(fmt(s.topay).into());
    window.set_sum_topay_b(fmt(s.topay_b).into());
    window.set_sum_topay_c(fmt(s.topay_c).into());
    window.set_sum_forecast(fmt_sign(s.forecast).into());
    window.set_sum_forecast_b(fmt(s.forecast_b).into());
    window.set_sum_forecast_c(fmt(s.forecast_c).into());
    window.set_sum_forecast_col(color_for(s.forecast));
    window.set_sum_balance(fmt_sign(s.balance).into());
    window.set_sum_balance_b(fmt(s.balance_b).into());
    window.set_sum_balance_c(fmt(s.balance_c).into());
    window.set_sum_balance_col(color_for(s.balance));

    // Per-section totals
    let income_total = money::sum(m.income.iter().map(Line::budget_total));
    let ret_total = money::sum(m.withdrawals.iter().map(|l| l.budget().0));
    let fix_budget = money::sum(m.fixed.iter().map(Line::budget_total));
    let var_budget = money::sum(m.variables.iter().map(Line::budget_total));
    let fix_paid = money::sum(m.fixed.iter().map(Line::paid));
    let var_paid = money::sum(m.variables.iter().map(Line::paid));
    let ret_paid = money::sum(m.withdrawals.iter().map(Line::paid));

    window.set_sum_sec_income(fmt(income_total).into());
    window.set_sum_sec_withdrawals(fmt(ret_total).into());
    window.set_sum_withdrawals(fmt(ret_total).into());
    window.set_sum_sec_fixed(fmt(fix_budget).into());
    window.set_sum_sec_variable(fmt(var_budget).into());

    // Bar chart data
    let chart_max = [ret_total, fix_budget, var_budget]
        .iter()
        .cloned()
        .fold(1.0_f64, f64::max);
    window.set_chart_ret_budget(ret_total as f32);
    window.set_chart_ret_paid(ret_paid as f32);
    window.set_chart_fix_budget(fix_budget as f32);
    window.set_chart_fix_paid(fix_paid as f32);
    window.set_chart_var_budget(var_budget as f32);
    window.set_chart_var_paid(var_paid as f32);
    window.set_chart_max(chart_max as f32);

    // Translated month name
    let month_keys = [
        "jan", "feb", "mar", "apr", "mai", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let mi = MONTHS
        .iter()
        .position(|&x| x == state.current_month.as_str())
        .unwrap_or(0);
    let tr = i18n::get_translations(&state.storage.cfg.lang);
    let translated_month = tr
        .get(month_keys[mi])
        .copied()
        .unwrap_or(&state.current_month);
    window.set_month_name(translated_month.into());

    // Sections open state
    window.set_sections_open(make_bool_model(&state.sections_open));

    // Lines + payments per section
    window.set_sec0_lines(make_line_items(&m.income));
    window.set_sec1_lines(make_line_items(&m.withdrawals));
    window.set_sec2_lines(make_line_items(&m.fixed));
    window.set_sec3_lines(make_line_items(&m.variables));

    window.set_sec0_payments(make_payment_items(&m.income));
    window.set_sec1_payments(make_payment_items(&m.withdrawals));
    window.set_sec2_payments(make_payment_items(&m.fixed));
    window.set_sec3_payments(make_payment_items(&m.variables));

    let empty = vec![];
    window.set_sec0_expanded(make_bool_model(
        state.lines_expanded.first().unwrap_or(&empty),
    ));
    window.set_sec1_expanded(make_bool_model(
        state.lines_expanded.get(1).unwrap_or(&empty),
    ));
    window.set_sec2_expanded(make_bool_model(
        state.lines_expanded.get(2).unwrap_or(&empty),
    ));
    window.set_sec3_expanded(make_bool_model(
        state.lines_expanded.get(3).unwrap_or(&empty),
    ));

    push_register(window, state);
    push_details(window, state);
}

// ── Line details, reminders, lock ─────────────────────────────────────────────

pub fn push_details(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let details = Details::get(window);
    let categories: Vec<SharedString> = state
        .storage
        .data
        .categories
        .iter()
        .map(SharedString::from)
        .collect();
    details.set_categories(ModelRc::new(VecModel::from(categories)));
    details.set_reminder_days(cfg.reminder_days as i32);
    details.set_reminder_hour(cfg.reminder_hour as i32);
    details.set_notify_enabled(cfg.notify_enabled);
    crate::notify::refresh(&state.storage);

    let reminders: Vec<ReminderItem> = reminders::due_soon(
        &state.storage.data,
        jiff::ZonedDateTime::now().date(),
        cfg.reminder_days,
    )
    .into_iter()
    .map(|r| ReminderItem {
        name: r.name.into(),
        due: r.due.into(),
        amount: format!("{} {}", fmt(r.amount), cfg.currency).into(),
        overdue: r.overdue,
    })
    .collect();
    details.set_reminders(ModelRc::new(VecModel::from(reminders)));

    AppLock::get(window).set_enabled(!cfg.master_hash.is_empty());
}

// ── Register ──────────────────────────────────────────────────────────────────

pub fn push_register(window: &AppWindow, state: &AppState) {
    let Some(m) = state.month() else { return };
    let lang = &state.storage.cfg.lang;
    let sec_names = ["sec_income", "sec_withdrawals", "sec_fixed", "sec_variable"]
        .map(|key| i18n::tr(lang, key));
    let sections: [&Vec<Line>; 4] = [&m.income, &m.withdrawals, &m.fixed, &m.variables];

    let mut entries: Vec<(String, String, String, f64)> = vec![];
    for (si, lines) in sections.iter().enumerate() {
        for line in lines.iter() {
            for p in &line.payments {
                entries.push((
                    p.date.clone(),
                    line.name.clone(),
                    sec_names.get(si).cloned().unwrap_or_default(),
                    p.amount,
                ));
            }
        }
    }

    if state.register_asc {
        entries.sort_by(|a, b| a.0.cmp(&b.0));
    } else {
        entries.sort_by(|a, b| b.0.cmp(&a.0));
    }

    let items: Vec<RegisterEntry> = entries
        .iter()
        .map(|(d, l, s, a)| RegisterEntry {
            date: d.clone().into(),
            label: l.clone().into(),
            section: s.clone().into(),
            amount: *a as f32,
        })
        .collect();

    window.set_register_entries(ModelRc::new(VecModel::from(items)));
    window.set_register_asc(state.register_asc);
}

// ── Annual charts ─────────────────────────────────────────────────────────────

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

// ── Debts ─────────────────────────────────────────────────────────────────────

pub fn push_debts(window: &AppWindow, state: &AppState) {
    let debts = &state.storage.data.debts;

    let total_due = money::sum(debts.iter().map(|d| d.balance));
    let total_neg = money::sum(debts.iter().map(|d| d.balance_ok));
    let settled: i32 = debts
        .iter()
        .filter(|d| d.balance_ok >= d.balance && d.balance > 0.0)
        .count() as i32;

    window.set_debts_total_due(fmt(total_due).into());
    window.set_debts_total_neg(fmt(total_neg).into());
    window.set_debts_settled(settled);

    let items: Vec<DebtItem> = debts
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let ds = debt_stats(&state.storage.data, &d.id);
            let amounts: Vec<SharedString> = debt_month_amounts(&state.storage.data, &d.id)
                .iter()
                .map(|&v| {
                    if v > 0.004 {
                        fmt(v).into()
                    } else {
                        SharedString::default()
                    }
                })
                .collect();
            let target = if d.balance_ok > 0.0 {
                d.balance_ok
            } else {
                d.balance
            };
            let left = round2(target - ds.paid);
            let cleared = ds.paid > 0.0 && left <= 0.005;
            let level = if ds.planned > 0.0 || cleared {
                2
            } else if d.balance_ok > 0.0 {
                1
            } else {
                0
            };
            DebtItem {
                rep: d.rep.clone().into(),
                creditor: d.creditor.clone().into(),
                pursuit: d.pursuit.clone().into(),
                balance: d.balance as f32,
                balance_ok: d.balance_ok as f32,
                status: d.status.clone().into(),
                date: d.date.clone().into(),
                idx: i as i32,
                planned: fmt(ds.planned).into(),
                paid: fmt(ds.paid).into(),
                left: fmt(left.max(0.0)).into(),
                level,
                amounts: ModelRc::new(VecModel::from(amounts)),
            }
        })
        .collect();
    window.set_debts_list(ModelRc::new(VecModel::from(items)));
}

// ── Savings ───────────────────────────────────────────────────────────────────

pub fn push_savings(window: &AppWindow, state: &AppState) {
    let projects = &state.storage.data.savings.savings;
    let items: Vec<SavingsEntry> = projects
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let has_rows = !p.rows.is_empty();
            let rows_total = money::sum(p.rows.iter().map(|r| r.saved));
            let rows_target = money::sum(p.rows.iter().map(|r| r.target));
            let total = if has_rows { rows_total } else { p.saved };
            let target = if has_rows && rows_target > 0.01 {
                rows_target
            } else {
                p.target
            };
            let pct = if target > 0.01 {
                ((total / target) * 100.0).min(100.0) as i32
            } else {
                0
            };

            let row_items: Vec<SavingsRowItem> = p
                .rows
                .iter()
                .enumerate()
                .map(|(ri, r)| {
                    let rpct = if r.target > 0.01 {
                        ((r.saved / r.target) * 100.0).min(100.0) as i32
                    } else {
                        0
                    };
                    SavingsRowItem {
                        name: r.name.clone().into(),
                        saved: r.saved as f32,
                        target: r.target as f32,
                        percent: rpct,
                        idx: ri as i32,
                    }
                })
                .collect();

            SavingsEntry {
                label: p.label.clone().into(),
                saved: total as f32,
                target: target as f32,
                percent: pct,
                idx: i as i32,
                open: p.open,
                rows: ModelRc::new(VecModel::from(row_items)),
            }
        })
        .collect();
    window.set_savings_list(ModelRc::new(VecModel::from(items)));
}

// ── Expenses ──────────────────────────────────────────────────────────────────

fn make_expense_section(label: &str, lines: &[ExpenseEntry]) -> ExpenseSection {
    let mut sec_total = 0.0_f64;
    let el: Vec<ExpenseLine> = lines
        .iter()
        .map(|fl| {
            let t = money::sum(fl.monthly.iter().copied());
            sec_total = round2(sec_total + t);
            ExpenseLine {
                name: fl.name.clone().into(),
                m0: fl.monthly[0] as f32,
                m1: fl.monthly[1] as f32,
                m2: fl.monthly[2] as f32,
                m3: fl.monthly[3] as f32,
                m4: fl.monthly[4] as f32,
                m5: fl.monthly[5] as f32,
                m6: fl.monthly[6] as f32,
                m7: fl.monthly[7] as f32,
                m8: fl.monthly[8] as f32,
                m9: fl.monthly[9] as f32,
                m10: fl.monthly[10] as f32,
                m11: fl.monthly[11] as f32,
                total: t as f32,
            }
        })
        .collect();
    ExpenseSection {
        label: label.into(),
        lines: ModelRc::new(VecModel::from(el)),
        total: sec_total as f32,
    }
}

pub fn push_expenses(window: &AppWindow, state: &AppState) {
    let expenses = &state.storage.data.expenses;
    let tr = i18n::get_translations(&state.storage.cfg.lang);
    let l = |k: &str| -> String { tr.get(k).copied().unwrap_or(k).to_string() };
    window.set_expenses_fixed(make_expense_section(&l("sec_fixed"), &expenses.fixed));
    window.set_expenses_occasional(make_expense_section(
        &l("sec_variable"),
        &expenses.occasional,
    ));
    window.set_expenses_withdrawals(make_expense_section(
        &l("sec_withdrawals"),
        &expenses.withdrawals,
    ));
}

// ── Projection ─────────────────────────────────────────────────────────────────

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
            step: fmt(c.delta_val).into(),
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
            let balance: f64 = vc
                .columns
                .iter()
                .enumerate()
                .map(|(ci, c)| {
                    let v = p.values.get(ci).copied().unwrap_or(0.0);
                    if c.is_income { v } else { -v }
                })
                .sum();
            ProjBracket {
                cells: ModelRc::new(VecModel::from(cells)),
                balance: fmt(balance).into(),
                negative: money::cents(balance) < 0,
                idx: pi as i32,
            }
        })
        .collect();
    window.set_proj_brackets(ModelRc::new(VecModel::from(pals)));
    window.set_proj_n_brackets(vc.n_brackets as i32);
}

// ── Settings ──────────────────────────────────────────────────────────────────

const CURRENCIES: [(&str, &str); 10] = [
    ("$", "cur_usd"),
    ("€", "cur_eur"),
    ("£", "cur_gbp"),
    ("¥", "cur_jpy"),
    ("CHF", "cur_chf"),
    ("CNY", "cur_cny"),
    ("AUD", "cur_aud"),
    ("CAD", "cur_cad"),
    ("HKD", "cur_hkd"),
    ("NZD", "cur_nzd"),
];

/// The known currencies sorted by name, plus the typed one when it is none of them.
pub fn push_currencies(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let mut known: Vec<(&str, String)> = CURRENCIES
        .iter()
        .map(|&(code, key)| (code, format!("{} ({code})", i18n::tr(&cfg.lang, key))))
        .collect();
    known.sort_by_key(|(_, name)| name.to_lowercase());
    if !known.iter().any(|(code, _)| *code == cfg.currency) {
        known.push((&cfg.currency, cfg.currency.clone()));
    }
    let currencies: Vec<Choice> = known
        .into_iter()
        .map(|(code, name)| Choice {
            code: code.into(),
            name: name.into(),
        })
        .collect();
    window.set_settings_currencies(ModelRc::new(VecModel::from(currencies)));
}

pub fn push_settings(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let active_slug = &cfg.active;

    let items: Vec<ProfileItem> = cfg
        .profiles
        .iter()
        .enumerate()
        .map(|(i, p)| ProfileItem {
            name: p.name.clone().into(),
            slug: p.slug.clone().into(),
            active: p.slug == *active_slug,
            idx: i as i32,
        })
        .collect();
    window.set_settings_profiles(ModelRc::new(VecModel::from(items)));
    window.set_settings_active_slug(active_slug.as_str().into());
    let profiles: Vec<Choice> = cfg
        .profiles
        .iter()
        .map(|p| Choice {
            code: p.slug.as_str().into(),
            name: p.name.as_str().into(),
        })
        .collect();
    window.set_settings_profile_choices(ModelRc::new(VecModel::from(profiles)));
    let years: Vec<Choice> = years::all()
        .map(|year| Choice {
            code: year.to_string().into(),
            name: year.to_string().into(),
        })
        .collect();
    let every_year = Choice {
        code: "all".into(),
        name: i18n::tr(&cfg.lang, "cfg_all_years").into(),
    };
    let io_years: Vec<Choice> = std::iter::once(every_year)
        .chain(years.iter().cloned())
        .collect();
    window.set_settings_years(ModelRc::new(VecModel::from(years)));
    window.set_settings_io_years(ModelRc::new(VecModel::from(io_years)));
    window.set_settings_year(cfg.year.to_string().into());

    let automatic = (i18n::AUTO, i18n::tr(&cfg.lang, "lang_auto"));
    let languages: Vec<Choice> = std::iter::once(automatic)
        .chain(i18n::languages())
        .map(|(code, name)| Choice {
            code: code.into(),
            name: name.into(),
        })
        .collect();
    window.set_settings_languages(ModelRc::new(VecModel::from(languages)));
    push_currencies(window, state);
    window.set_settings_lang(cfg.lang.as_str().into());

    // DAV credentials are global
    window.set_settings_dav_url(cfg.dav_url.clone().into());
    window.set_settings_dav_user(cfg.dav_user.clone().into());
    window.set_settings_dav_pass(cfg.dav_pass.clone().into());
    window.set_settings_dav2_url(cfg.dav2_url.clone().into());
    window.set_settings_dav2_user(cfg.dav2_user.clone().into());
    window.set_settings_dav2_pass(cfg.dav2_pass.clone().into());
    window.set_settings_dav2_enabled(cfg.dav2_enabled);

    let nextcloud_server = nextcloud::server_of(&cfg.dav_url);
    let (provider, name) = if cfg.has_dropbox() {
        (callbacks_cloud::DROPBOX, "Dropbox")
    } else if nextcloud_server.is_some() {
        (callbacks_cloud::NEXTCLOUD, "Nextcloud")
    } else if cfg.has_dav() {
        (callbacks_cloud::WEBDAV, "WebDAV")
    } else {
        (callbacks_cloud::NEXTCLOUD, "WebDAV")
    };
    window.set_cloud_provider(provider);
    window.set_cloud_folder(cfg.folder.as_str().into());
    window.set_cloud_name(name.into());
    window.set_cloud_server(nextcloud_server.unwrap_or_default().into());
    window.set_dropbox_connected(cfg.has_dropbox());
    window
        .set_nextcloud_connected(!cfg.has_dropbox() && cfg.has_dav() && nextcloud_server.is_some());

    let prof = state.storage.active_profile();
    window.set_settings_currency_edit(cfg.currency.clone().into());
    window.set_profile_name(prof.name.clone().into());
    window.set_currency(cfg.currency.clone().into());
    window.set_settings_backup_local(cfg.backup_local);
    window.set_settings_backup_webdav(cfg.backup_webdav);
    window.set_settings_data_dir_display(state.storage.data_dir_display().into());
    window.set_settings_backup_dir_display(state.storage.backup_dir_display().into());
    window.set_settings_data_dir_edit(cfg.data_dir.clone().into());
    window.set_show_debts(cfg.show_debts);
    window.set_show_savings(cfg.show_savings);
    window.set_show_expenses(cfg.show_expenses);
    window.set_show_projection(cfg.show_projection);
    window.set_show_rebates(cfg.show_rebates);
    window.set_show_charts(cfg.show_charts);
    push_details(window, state);
}

// ── i18n ──────────────────────────────────────────────────────────────────────

pub fn push_i18n(window: &AppWindow, lang: &str) {
    let tr = i18n::get_translations(lang);
    let i = I18n::get(window);
    macro_rules! set {
        ($prop:ident, $key:expr) => {
            if let Some(&v) = tr.get($key) {
                i.$prop(slint::SharedString::from(v));
            }
        };
    }
    set!(set_cfg_language, "cfg_language");
    set!(set_jan, "jan");
    set!(set_feb, "feb");
    set!(set_mar, "mar");
    set!(set_apr, "apr");
    set!(set_mai, "mai");
    set!(set_jun, "jun");
    set!(set_jul, "jul");
    set!(set_aug, "aug");
    set!(set_sep, "sep");
    set!(set_oct, "oct");
    set!(set_nov, "nov");
    set!(set_dec, "dec");
    set!(set_tab_debts, "tab_debts");
    set!(set_tab_savings, "tab_savings");
    set!(set_tab_expenses, "tab_expenses");
    set!(set_tab_projection, "tab_projection");
    set!(set_tab_charts, "tab_charts");
    set!(set_tab_config, "tab_config");
    set!(set_card_income, "card_income");
    set!(set_card_withdrawals, "card_withdrawals");
    set!(set_card_paid, "card_paid");
    set!(set_card_to_pay, "card_to_pay");
    set!(set_card_forecast, "card_forecast");
    set!(set_card_balance, "card_balance");
    set!(set_col_bank, "col_bank");
    set!(set_col_cash, "col_cash");
    set!(set_col_total, "col_total");
    set!(set_col_to_withdraw, "col_to_withdraw");
    set!(set_col_withdrawn, "col_withdrawn");
    set!(set_sec_income, "sec_income");
    set!(set_sec_withdrawals, "sec_withdrawals");
    set!(set_sec_fixed, "sec_fixed");
    set!(set_sec_variable, "sec_variable");
    set!(set_col_bank_hdr, "col_bank_hdr");
    set!(set_col_cash_hdr, "col_cash_hdr");
    set!(set_col_paid, "col_paid");
    set!(set_col_left, "col_left");
    set!(set_chart_budget_vs, "chart_budget_vs");
    set!(set_chart_withdrawals, "chart_withdrawals");
    set!(set_chart_fixed, "chart_fixed");
    set!(set_chart_variable, "chart_variable");
    set!(set_reg_title, "reg_title");
    set!(set_reg_date_asc, "reg_date_asc");
    set!(set_reg_date_desc, "reg_date_desc");
    set!(set_reg_date, "reg_date");
    set!(set_reg_label, "reg_label");
    set!(set_reg_section, "reg_section");
    set!(set_reg_amount, "reg_amount");
    set!(set_reg_no_payments, "reg_no_payments");
    set!(set_pay_date, "pay_date");
    set!(set_pay_amount, "pay_amount");
    set!(set_pay_no, "pay_no");
    set!(set_add_entry, "add_entry");
    set!(set_new_entry, "new_entry");
    set!(set_rec_title, "rec_title");
    set!(set_rec_frequency, "rec_frequency");
    set!(set_rec_every_1, "rec_every_1");
    set!(set_rec_every_2, "rec_every_2");
    set!(set_rec_every_3, "rec_every_3");
    set!(set_rec_every_6, "rec_every_6");
    set!(set_rec_every_12, "rec_every_12");
    set!(set_rec_past, "rec_past");
    set!(set_rec_cancel, "rec_cancel");
    set!(set_rec_disable, "rec_disable");
    set!(set_rec_apply, "rec_apply");
    set!(set_deb_title, "deb_title");
    set!(set_deb_total_due, "deb_total_due");
    set!(set_deb_negotiated, "deb_negotiated");
    set!(set_deb_settled, "deb_settled");
    set!(set_deb_add, "deb_add");
    set!(set_deb_rep, "deb_rep");
    set!(set_deb_pursuit, "deb_pursuit");
    set!(set_deb_due, "deb_due");
    set!(set_deb_neg, "deb_neg");
    set!(set_deb_status, "deb_status");
    set!(set_deb_date, "deb_date");
    set!(set_deb_badge, "deb_badge");
    set!(set_deb_planned, "deb_planned");
    set!(set_deb_paid, "deb_paid");
    set!(set_deb_left, "deb_left");
    set!(set_deb_to_month, "deb_to_month");
    set!(set_deb_start, "deb_start");
    set!(set_sav_title, "sav_title");
    set!(set_sav_add_project, "sav_add_project");
    set!(set_sav_add_entry, "sav_add_entry");
    set!(set_exp_title, "exp_title");
    set!(set_exp_name, "exp_name");
    set!(set_exp_total, "exp_total");
    set!(set_proj_title, "proj_title");
    set!(set_proj_subtitle, "proj_subtitle");
    set!(set_proj_columns, "proj_columns");
    set!(set_proj_add_col, "proj_add_col");
    set!(set_proj_generate, "proj_generate");
    set!(set_proj_clear, "proj_clear");
    set!(set_proj_add_bracket, "proj_add_bracket");
    set!(set_proj_no_brackets, "proj_no_brackets");
    set!(set_proj_balance, "proj_balance");
    set!(set_charts_title, "charts_title");
    set!(set_charts_income, "charts_income");
    set!(set_charts_paid, "charts_paid");
    set!(set_charts_to_pay, "charts_to_pay");
    set!(set_charts_withdrawals, "charts_withdrawals");
    set!(set_charts_forecast, "charts_forecast");
    set!(set_charts_balance, "charts_balance");
    set!(set_charts_cumul, "charts_cumul");
    set!(set_charts_exp, "charts_exp");
    set!(set_cfg_title, "cfg_title");
    set!(set_cfg_profiles, "cfg_profiles");
    set!(set_cfg_add_profile, "cfg_add_profile");
    set!(set_cfg_use, "cfg_use");
    set!(set_cfg_currency, "cfg_currency");
    set!(set_cfg_tabs, "cfg_tabs");
    set!(set_cfg_theme, "cfg_theme");
    set!(set_cfg_dark_to_light, "cfg_dark_to_light");
    set!(set_cfg_light_to_dark, "cfg_light_to_dark");
    set!(set_cfg_webdav, "cfg_webdav");
    set!(set_cfg_cloud, "cfg_cloud");
    set!(set_cfg_server, "cfg_server");
    set!(set_cfg_folder, "cfg_folder");
    set!(set_cfg_sign_in, "cfg_sign_in");
    set!(set_cfg_browser_wait, "cfg_browser_wait");
    set!(set_cfg_cancel, "rec_cancel");
    set!(set_cfg_connected, "t_connected");
    set!(set_cfg_url, "cfg_url");
    set!(set_cfg_user, "cfg_user");
    set!(set_cfg_password, "cfg_password");
    set!(set_cfg_save, "cfg_save");
    set!(set_cfg_test, "cfg_test");
    set!(set_cfg_clear, "cfg_clear");
    set!(set_cfg_export, "cfg_export");
    set!(set_cfg_import, "cfg_import");
    set!(set_cfg_data, "cfg_data");
    set!(set_cfg_reset, "cfg_reset");
    set!(set_cfg_statement_title, "cfg_statement_title");
    set!(set_cfg_statement_import_desc, "cfg_statement_import_desc");
    set!(set_cfg_statement_export_desc, "cfg_statement_export_desc");
    set!(set_cfg_import_csv, "cfg_import_csv");
    set!(set_cfg_import_ofx, "cfg_import_ofx");
    set!(set_cfg_export_csv, "cfg_export_csv");
    set!(set_cfg_export_ofx, "cfg_export_ofx");
    set!(set_cfg_hash_title, "cfg_hash_title");
    set!(set_cfg_hash_desc, "cfg_hash_desc");
    set!(set_cfg_hash_data, "cfg_hash_data");
    set!(set_cfg_hash_exe, "cfg_hash_exe");
    set!(set_cfg_webdav2, "cfg_webdav2");
    set!(set_cfg_enabled, "cfg_enabled");
    set!(set_cfg_disabled, "cfg_disabled");
    set!(set_det_more, "det_more");
    set!(set_det_due, "det_due");
    set!(set_det_doc, "det_doc");
    set!(set_det_category, "det_category");
    set!(set_det_none, "det_none");
    set!(set_rem_title, "rem_title");
    set!(set_rem_overdue, "rem_overdue");
    set!(set_cfg_reminder, "cfg_reminder");
    set!(set_cfg_notifications, "cfg_notifications");
    set!(set_cfg_days_before, "cfg_days_before");
    set!(set_cfg_time, "cfg_time");
    set!(set_cfg_year, "cfg_year");
    set!(set_rem_none, "rem_none");
    set!(set_cfg_manual_io, "cfg_manual_io");
    set!(set_cfg_export_short, "cfg_export_short");
    set!(set_cfg_browse, "cfg_browse");
    set!(set_cfg_categories, "cfg_categories");
    set!(set_chart_months, "chart_months");
    set!(set_chart_categories, "chart_categories");
    set!(set_cfg_master, "cfg_master");
    set!(set_cfg_master_current, "cfg_master_current");
    set!(set_cfg_master_new, "cfg_master_new");
    set!(set_cfg_master_hint, "cfg_master_hint");
    set!(set_lock_unlock, "lock_unlock");
    set!(set_proj_amount, "proj_amount");
    set!(set_tab_rebates, "tab_rebates");
    set!(set_reb_discount, "reb_discount");
    set!(set_reb_refund, "reb_refund");
    set!(set_reb_line, "reb_line");
    set!(set_reb_amount, "reb_amount");
    set!(set_proj_step, "proj_step");
    set!(set_cfg_backup, "cfg_backup");
    set!(set_cfg_backup_local, "cfg_backup_local");
    set!(set_cfg_backup_webdav, "cfg_backup_webdav");
    set!(set_cfg_data_dir, "cfg_data_dir");
    set!(set_cfg_backups, "cfg_backups");
    set!(set_status_sync, "status_sync");
    set!(set_status_offline, "status_offline");
    set!(set_status_local, "status_local");
    set!(set_mon_jan, "mon_jan");
    set!(set_mon_feb, "mon_feb");
    set!(set_mon_mar, "mon_mar");
    set!(set_mon_apr, "mon_apr");
    set!(set_mon_mai, "mon_mai");
    set!(set_mon_jun, "mon_jun");
    set!(set_mon_jul, "mon_jul");
    set!(set_mon_aug, "mon_aug");
    set!(set_mon_sep, "mon_sep");
    set!(set_mon_oct, "mon_oct");
    set!(set_mon_nov, "mon_nov");
    set!(set_mon_dec, "mon_dec");
}
