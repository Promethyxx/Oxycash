// oxycash-rs - push/month.rs
use slint::{Global, ModelRc, VecModel};

use crate::compute::compute_summary;
use crate::i18n;
use crate::model::{KIND_CREDIT_CARD, KIND_DEBT, Line, MONTHS, fmt, fmt_sign};
use crate::money::Money;
use crate::reminders;
use crate::state::AppState;
use crate::ui_helpers::{color_for, make_bool_model, make_line_items, make_payment_items};
use crate::{AppLock, AppWindow, CategoryItem, DebtChoice, Details, RegisterEntry, ReminderItem};

#[cfg(target_os = "android")]
fn push_widget(state: &AppState) -> Result<(), crate::error::Error> {
    // The widget keeps its figures while the data is locked
    if crate::security::crypt::locked(&state.storage.cfg.active) {
        return Ok(());
    }
    let key = crate::model::detect_budget_month(state.storage.cfg.month_start);
    let Some(m) = state.storage.data.months.get(key) else {
        return Err(crate::error::Error::Message(format!(
            "month {key} not found"
        )));
    };
    let s = compute_summary(m);
    let tr = i18n::get_translations(&state.storage.cfg.lang);
    let t = |k: &str| tr.get(k).copied().unwrap_or("").to_string();
    let total_color = if s.balance > Money::from(0.01) {
        0xFF7BC47F
    } else if s.balance < Money::from(-0.01) {
        0xFFE05555
    } else {
        0xFFE8E4DE
    };
    crate::platform::widget::update(crate::platform::widget::WidgetData {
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

pub fn push_month(window: &AppWindow, state: &AppState) {
    #[cfg(target_os = "android")]
    let _ = push_widget(state);

    let Some(m) = state.month() else { return };

    // Summary cards
    super::push_month_lock(window, state);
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
    let income_total = m.income.iter().map(Line::budget_total).sum::<Money>();
    let ret_total = m.withdrawals.iter().map(|l| l.budget().0).sum::<Money>();
    let fix_budget = m.fixed.iter().map(Line::budget_total).sum::<Money>();
    let var_budget = m.variables.iter().map(Line::budget_total).sum::<Money>();
    let fix_paid = m.fixed.iter().map(Line::paid).sum::<Money>();
    let var_paid = m.variables.iter().map(Line::paid).sum::<Money>();
    let ret_paid = m.withdrawals.iter().map(Line::paid).sum::<Money>();

    window.set_sum_sec_income(fmt(income_total).into());
    window.set_sum_sec_withdrawals(fmt(ret_total).into());
    window.set_sum_withdrawals(fmt(ret_total).into());
    window.set_sum_sec_fixed(fmt(fix_budget).into());
    window.set_sum_sec_variable(fmt(var_budget).into());

    // Bar chart data
    let chart_max = [ret_total, fix_budget, var_budget]
        .iter()
        .map(|v| v.to_f64())
        .fold(1.0, f64::max);
    window.set_chart_ret_budget(ret_total.to_f32());
    window.set_chart_ret_paid(ret_paid.to_f32());
    window.set_chart_fix_budget(fix_budget.to_f32());
    window.set_chart_fix_paid(fix_paid.to_f32());
    window.set_chart_var_budget(var_budget.to_f32());
    window.set_chart_var_paid(var_paid.to_f32());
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
    window.set_sec0_lines(make_line_items(&m.income, &state.storage.data));
    window.set_sec1_lines(make_line_items(&m.withdrawals, &state.storage.data));
    window.set_sec2_lines(make_line_items(&m.fixed, &state.storage.data));
    window.set_sec3_lines(make_line_items(&m.variables, &state.storage.data));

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

pub fn push_details(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let details = Details::get(window);
    let categories: Vec<CategoryItem> = state
        .storage
        .data
        .categories
        .iter()
        .map(|c| CategoryItem {
            id: c.id.as_str().into(),
            name: c.name.as_str().into(),
            kind: c.kind.as_str().into(),
        })
        .collect();
    let choices: Vec<DebtChoice> = state
        .storage
        .data
        .debts
        .iter()
        .filter(|d| !d.receivable && !d.id.is_empty())
        .map(|d| DebtChoice {
            id: d.id.as_str().into(),
            name: d.creditor.as_str().into(),
            kind: if d.kind == KIND_CREDIT_CARD {
                KIND_CREDIT_CARD
            } else {
                KIND_DEBT
            }
            .into(),
        })
        .collect();
    details.set_debt_choices(ModelRc::new(VecModel::from(choices)));
    details.set_categories(ModelRc::new(VecModel::from(categories)));
    details.set_reminder_days(cfg.reminder_days as i32);
    details.set_reminder_hour(cfg.reminder_hour as i32);
    details.set_notify_enabled(cfg.notify_enabled);
    crate::platform::notify::refresh(&state.storage);

    let today = jiff::ZonedDateTime::now().date();
    let mut due = reminders::due_soon(&state.storage.data, today, cfg.reminder_days);
    due.extend(reminders::invoices_due(
        &state.storage.data,
        today,
        cfg.reminder_days,
    ));
    due.sort_by(|a, b| a.due.cmp(&b.due));
    let reminders: Vec<ReminderItem> = due
        .into_iter()
        .map(|r| ReminderItem {
            name: reminders::label(&r.name, r.incoming).into(),
            due: r.due.into(),
            amount: format!("{} {}", fmt(r.amount), cfg.currency).into(),
            overdue: r.overdue,
        })
        .collect();
    details.set_reminders(ModelRc::new(VecModel::from(reminders)));

    AppLock::get(window).set_enabled(cfg.has_password(&cfg.active));
}

pub fn push_register(window: &AppWindow, state: &AppState) {
    let Some(m) = state.month() else { return };
    let lang = &state.storage.cfg.lang;
    let sec_names = ["sec_income", "sec_withdrawals", "sec_fixed", "sec_variable"]
        .map(|key| i18n::tr(lang, key));
    let sections: [&Vec<Line>; 4] = [&m.income, &m.withdrawals, &m.fixed, &m.variables];

    let mut entries: Vec<(String, String, String, Money)> = vec![];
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
            amount: fmt(*a).into(),
            positive: *a >= Money::ZERO,
        })
        .collect();

    window.set_register_entries(ModelRc::new(VecModel::from(items)));
    window.set_register_asc(state.register_asc);
}
