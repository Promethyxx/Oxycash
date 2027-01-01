// oxycash-rs - callbacks/data.rs
// Callbacks: debt management, savings projects/rows, projection columns/paliers.
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

use crate::AppWindow;
use crate::callbacks::settings::save_file;
use crate::compute::{
    debts_for_export, move_debt_lines, recurrence_amounts, rename_debt, set_debt_months,
    sync_expenses_from_months,
};
use crate::i18n::tr;
use crate::model::{
    Debt, DebtNote, KIND_CREDIT_CARD, ProjectionColumn, SavingsProject, SavingsRow,
    debts_from_json, debts_to_json, new_debt_id, savings_from_json, savings_to_json,
};
use crate::money::{self, Money};
use crate::push::{push_debts, push_month, push_projection, push_savings};
use crate::state::{AppState, lock};
use crate::ui_helpers::show_toast;

fn lang_of(state: &Arc<Mutex<AppState>>) -> String {
    lock(state).storage.cfg.lang.clone()
}

fn set_debt_field(st: &mut AppState, i: usize, f: &str, v: String) -> bool {
    if i >= st.storage.data.debts.len() {
        return false;
    }
    let mut rename: Option<(String, String)> = None;
    let mut kind_changed: Option<(String, bool)> = None;
    {
        let d = &mut st.storage.data.debts[i];
        match f {
            "creditor" => {
                d.creditor = v.clone();
                rename = Some((d.id.clone(), v));
            }
            "rep" => d.rep = v,
            "pursuit" => d.pursuit = v,
            "balance" => {
                if let Some(n) = money::parse(&v) {
                    d.balance = n;
                }
            }
            "balance-ok" => {
                if let Some(n) = money::parse(&v) {
                    d.balance_ok = n;
                }
            }
            "status" => d.status = v,
            "rate" => {
                if let Some(n) = money::parse_number(&v) {
                    d.rate = n.max(0.0);
                }
            }
            "fee" => {
                if let Some(n) = money::parse(&v) {
                    d.fee = n.max(Money::ZERO);
                }
            }
            "kind" => {
                d.kind = if v == "1" {
                    KIND_CREDIT_CARD.to_string()
                } else {
                    String::new()
                };
            }
            "date" => d.date = v,
            "note-add" => d.notes.push(DebtNote::default()),
            f if f.starts_with("extra:") => {
                let key = &f["extra:".len()..];
                d.extras.retain(|k| k != key);
                if v == "1" {
                    d.extras.push(key.to_string());
                } else {
                    match key {
                        "pursuit" => d.pursuit.clear(),
                        "balance-ok" => d.balance_ok = Money::ZERO,
                        "status" => d.status.clear(),
                        "rate" => d.rate = 0.0,
                        "fee" => d.fee = Money::ZERO,
                        _ => {}
                    }
                }
            }
            f if f.starts_with("note-") => {
                if let Some((kind, n)) = f["note-".len()..].split_once(':')
                    && let Ok(n) = n.parse::<usize>()
                    && n < d.notes.len()
                {
                    match kind {
                        "label" => d.notes[n].label = v,
                        "value" => d.notes[n].value = v,
                        "del" => {
                            d.notes.remove(n);
                        }
                        _ => {}
                    }
                }
            }
            "receivable" => {
                let receivable = v == "1";
                if d.receivable != receivable {
                    d.receivable = receivable;
                    kind_changed = Some((d.id.clone(), receivable));
                }
            }
            _ => {}
        }
    }
    if let Some((id, receivable)) = kind_changed {
        move_debt_lines(&mut st.storage.data, &id, receivable);
        for si in 0..4 {
            st.collapse_lines(si);
        }
        st.ensure_expanded();
        sync_expenses_from_months(st);
    }
    if let Some((id, name)) = rename {
        rename_debt(&mut st.storage.data, &id, &name);
        st.collapse_lines(3);
        st.ensure_expanded();
        sync_expenses_from_months(st);
    }
    true
}

#[cfg(not(target_os = "android"))]
fn pick_json(w: &AppWindow, lang: &str) -> Option<String> {
    let p = rfd::FileDialog::new()
        .add_filter("JSON", &["json"])
        .pick_file()?;
    match crate::security::crypt::read(&p) {
        Ok(raw) => Some(raw),
        Err(e) => {
            show_toast(w, &format!("{}: {}", tr(lang, "t_error"), e));
            None
        }
    }
}

#[cfg(target_os = "android")]
fn pick_json(w: &AppWindow, lang: &str) -> Option<String> {
    show_toast(w, &tr(lang, "t_no_import"));
    None
}

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    // ── Debts ─────────────────────────────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_debt(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let id = new_debt_id(st.storage.data.debts.len());
            st.storage.data.debts.push(Debt {
                id,
                ..Debt::default()
            });
            st.storage.save();
            push_debts(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_invoice(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let id = new_debt_id(st.storage.data.debts.len());
            st.storage.data.debts.push(Debt {
                id,
                receivable: true,
                ..Debt::default()
            });
            st.storage.save();
            push_debts(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_debt(move |key| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(idx) = st.debt_pos(&key).map(|i| i as i32) else {
                return;
            };
            let i = idx as usize;
            if i < st.storage.data.debts.len() {
                let id = st.storage.data.debts[i].id.clone();
                if !id.is_empty() {
                    for m in st.storage.data.months.values_mut() {
                        for lines in [
                            &mut m.income,
                            &mut m.withdrawals,
                            &mut m.fixed,
                            &mut m.variables,
                        ] {
                            for l in lines.iter_mut() {
                                if l.debt_id.as_deref() == Some(id.as_str()) {
                                    l.debt_id = None;
                                }
                            }
                        }
                    }
                }
                st.storage.data.debts.remove(i);
                st.storage.save();
                push_debts(&w, &st);
                push_month(&w, &st);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_update_debt_field(move |key, field, val| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(idx) = st.debt_pos(&key).map(|i| i as i32) else {
                return;
            };
            if set_debt_field(&mut st, idx as usize, field.as_str(), val.to_string()) {
                st.storage.save();
                push_debts(&w, &st);
                push_month(&w, &st);
            }
        });
    }

    {
        let state_ref = state.clone();
        window.on_commit_debt_field(move |key, field, val| {
            let mut st = lock(&state_ref);
            let Some(idx) = st.debt_pos(&key).map(|i| i as i32) else {
                return;
            };
            if set_debt_field(&mut st, idx as usize, field.as_str(), val.to_string()) {
                st.storage.save();
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_debt_to_month(move |key, creditor, amounts| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(idx) = st.debt_pos(&key).map(|i| i as i32) else {
                return;
            };
            let i = idx as usize;
            if i >= st.storage.data.debts.len() {
                return;
            }
            let mut values = [Money::ZERO; 12];
            for (m, part) in amounts.as_str().split(';').enumerate().take(12) {
                if let Some(v) = money::parse(part) {
                    values[m] = v.max(Money::ZERO);
                }
            }
            let name = creditor.trim().to_string();
            if !name.is_empty() {
                st.storage.data.debts[i].creditor = name.clone();
            }
            let badge = tr(&st.storage.cfg.lang, "deb_badge");
            set_debt_months(&mut st.storage.data, i, &values, &badge);
            let id = st.storage.data.debts[i].id.clone();
            if !name.is_empty() {
                rename_debt(&mut st.storage.data, &id, &name);
            }
            st.collapse_lines(3);
            st.ensure_expanded();
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
            push_debts(&w, &st);
            let msg = tr(&st.storage.cfg.lang, "t_updated");
            show_toast(&w, &msg);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_apply_debt_recurrence(move |key, creditor, amount, freq, start| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(idx) = st.debt_pos(&key).map(|i| i as i32) else {
                return;
            };
            let i = idx as usize;
            let amt = match money::parse(&amount) {
                Some(v) => v,
                None => {
                    let msg = tr(&st.storage.cfg.lang, "t_enter_amount");
                    show_toast(&w, &msg);
                    return;
                }
            };
            let name = creditor.trim().to_string();
            if i < st.storage.data.debts.len() && !name.is_empty() {
                st.storage.data.debts[i].creditor = name.clone();
            }
            if i < st.storage.data.debts.len() && st.storage.data.debts[i].id.is_empty() {
                st.storage.data.debts[i].id = new_debt_id(i);
            }
            let Some(values) = recurrence_amounts(
                &st.storage.data,
                i,
                amt,
                freq.max(1) as usize,
                start.max(0) as usize,
            ) else {
                let msg = tr(&st.storage.cfg.lang, "t_enter_amount");
                show_toast(&w, &msg);
                return;
            };
            let badge = tr(&st.storage.cfg.lang, "deb_badge");
            set_debt_months(&mut st.storage.data, i, &values, &badge);
            let id = st.storage.data.debts[i].id.clone();
            if !name.is_empty() {
                rename_debt(&mut st.storage.data, &id, &name);
            }
            st.collapse_lines(3);
            st.ensure_expanded();
            sync_expenses_from_months(&mut st);
            st.storage.save();
            push_month(&w, &st);
            push_debts(&w, &st);
            let msg = tr(&st.storage.cfg.lang, "t_updated");
            show_toast(&w, &msg);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_export_debts(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let st = lock(&state_ref);
            let list = debts_for_export(&st.storage.data);
            let fname = format!("oxycash_debts_{}.json", st.storage.cfg.active);
            let lang = st.storage.cfg.lang.clone();
            drop(st);
            if list.is_empty() {
                show_toast(&w, &tr(&lang, "t_nothing"));
                return;
            }
            save_file(&w, &lang, &fname, "json", debts_to_json(&list).as_bytes());
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_import_debts(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let lang = lang_of(&state_ref);
            let Some(raw) = pick_json(&w, &lang) else {
                return;
            };
            match debts_from_json(&raw) {
                Some(list) if !list.is_empty() => {
                    let mut st = lock(&state_ref);
                    let n = list.len();
                    for mut d in list {
                        d.id = new_debt_id(st.storage.data.debts.len());
                        st.storage.data.debts.push(d);
                    }
                    st.storage.save();
                    push_debts(&w, &st);
                    show_toast(
                        &w,
                        &format!("{} {} ✓", tr(&st.storage.cfg.lang, "t_imported"), n),
                    );
                }
                _ => show_toast(&w, &tr(&lang, "t_invalid")),
            }
        });
    }

    // ── Savings ───────────────────────────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_export_savings(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let st = lock(&state_ref);
            let list = st.storage.data.savings.savings.clone();
            let fname = format!("oxycash_savings_{}.json", st.storage.cfg.active);
            let lang = st.storage.cfg.lang.clone();
            drop(st);
            if list.is_empty() {
                show_toast(&w, &tr(&lang, "t_nothing"));
                return;
            }
            save_file(&w, &lang, &fname, "json", savings_to_json(&list).as_bytes());
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_import_savings(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let lang = lang_of(&state_ref);
            let Some(raw) = pick_json(&w, &lang) else {
                return;
            };
            match savings_from_json(&raw) {
                Some(list) if !list.is_empty() => {
                    let mut st = lock(&state_ref);
                    let n = list.len();
                    st.storage.data.savings.savings.extend(list);
                    st.storage.save();
                    push_savings(&w, &st);
                    show_toast(
                        &w,
                        &format!("{} {} ✓", tr(&st.storage.cfg.lang, "t_imported"), n),
                    );
                }
                _ => show_toast(&w, &tr(&lang, "t_invalid")),
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_saving(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let label = tr(&st.storage.cfg.lang, "def_project");
            st.storage.data.savings.savings.push(SavingsProject {
                label,
                ..SavingsProject::default()
            });
            st.storage.save();
            push_savings(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_saving(move |key| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(idx) = st.saving_pos(&key).map(|i| i as i32) else {
                return;
            };
            let i = idx as usize;
            if i < st.storage.data.savings.savings.len() {
                st.storage.data.savings.savings.remove(i);
                st.storage.save();
                push_savings(&w, &st);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_update_saving_field(move |key, field, val| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(idx) = st.saving_pos(&key).map(|i| i as i32) else {
                return;
            };
            let i = idx as usize;
            if i < st.storage.data.savings.savings.len() {
                let p = &mut st.storage.data.savings.savings[i];
                let f: String = field.into();
                let v: String = val.into();
                match f.as_str() {
                    "label" => p.label = v,
                    "montant" => {
                        if let Some(n) = money::parse(&v) {
                            p.saved = n;
                        }
                    }
                    "cible" => {
                        if let Some(n) = money::parse(&v) {
                            p.target = n;
                        }
                    }
                    _ => {}
                }
                st.storage.save();
                push_savings(&w, &st);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_toggle_saving(move |key| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(idx) = st.saving_pos(&key).map(|i| i as i32) else {
                return;
            };
            let i = idx as usize;
            if i < st.storage.data.savings.savings.len() {
                st.storage.data.savings.savings[i].open = !st.storage.data.savings.savings[i].open;
                st.storage.save();
                push_savings(&w, &st);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_saving_row(move |key| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some(pi) = st.saving_pos(&key).map(|i| i as i32) else {
                return;
            };
            let i = pi as usize;
            if i < st.storage.data.savings.savings.len() {
                let name = tr(&st.storage.cfg.lang, "def_item");
                st.storage.data.savings.savings[i].rows.push(SavingsRow {
                    name,
                    ..SavingsRow::default()
                });
                st.storage.data.savings.savings[i]
                    .rows
                    .sort_by_key(|a| a.name.to_lowercase());
                st.storage.save();
                push_savings(&w, &st);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_saving_row(move |project, row| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some((pi, ri)) = st.saving_row_pos(&project, &row) else {
                return;
            };
            let p = pi;
            let r = ri;
            if p < st.storage.data.savings.savings.len()
                && r < st.storage.data.savings.savings[p].rows.len()
            {
                st.storage.data.savings.savings[p].rows.remove(r);
                st.storage.save();
                push_savings(&w, &st);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_update_saving_row_field(move |project, row, field, val| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let Some((pi, ri)) = st.saving_row_pos(&project, &row) else {
                return;
            };
            let p = pi;
            let r = ri;
            if p < st.storage.data.savings.savings.len()
                && r < st.storage.data.savings.savings[p].rows.len()
            {
                let row = &mut st.storage.data.savings.savings[p].rows[r];
                let f: String = field.into();
                let v: String = val.into();
                match f.as_str() {
                    "name" => {
                        row.name = v;
                        st.storage.data.savings.savings[p]
                            .rows
                            .sort_by_key(|a| a.name.to_lowercase());
                    }
                    "montant" => {
                        if let Some(n) = money::parse(&v) {
                            row.saved = n;
                        }
                    }
                    "cible" => {
                        if let Some(n) = money::parse(&v) {
                            row.target = n;
                        }
                    }
                    _ => {}
                }
                st.storage.save();
                push_savings(&w, &st);
            }
        });
    }

    // ── Projection ─────────────────────────────────────────────────────────────

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_proj_bracket(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let line = st.storage.data.projection.next_line();
            st.storage.data.projection.brackets.push(line);
            st.storage.save();
            push_projection(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_proj_bracket(move |idx| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let i = idx as usize;
            if i < st.storage.data.projection.brackets.len() {
                st.storage.data.projection.brackets.remove(i);
                st.storage.save();
                push_projection(&w, &st);
            }
        });
    }

    // Typing is kept at once, without redrawing the field that has the focus.
    {
        let state_ref = state.clone();
        window.on_edit_proj_cell(move |line, column, val| {
            let mut st = lock(&state_ref);
            st.storage.data.projection.set_cell(
                line as usize,
                column as usize,
                typed_number(&val).into(),
            );
        });
    }

    {
        let state_ref = state.clone();
        window.on_edit_proj_column(move |idx, field, val| {
            let mut st = lock(&state_ref);
            let projection = &mut st.storage.data.projection;
            let i = idx as usize;
            match field.as_str() {
                "value" => projection.set_start(i, typed_number(&val).into()),
                "step" => {
                    if let Some(column) = projection.columns.get_mut(i) {
                        column.delta_val = typed_number(&val);
                    }
                }
                "name" => {
                    if let Some(column) = projection.columns.get_mut(i) {
                        column.name = val.to_string();
                    }
                }
                _ => {}
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_set_proj_column_type(move |idx, kind| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            if let Some(column) = st.storage.data.projection.columns.get_mut(idx as usize) {
                column.delta_type = kind.to_string();
            }
            st.storage.save();
            push_projection(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_commit_projection(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.save();
            push_projection(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_generate_via(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            if st.storage.data.projection.columns.is_empty() {
                return;
            }
            st.storage.data.projection.generate();
            st.storage.save();
            push_projection(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_clear_via(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            st.storage.data.projection.brackets.clear();
            st.storage.save();
            push_projection(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_add_proj_column(move || {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let name = tr(&st.storage.cfg.lang, "def_item");
            st.storage.data.projection.columns.push(ProjectionColumn {
                name,
                value: Money::ZERO,
                is_income: false,
                delta_type: "fixed".into(),
                delta_val: 0.0,
            });
            for p in &mut st.storage.data.projection.brackets {
                p.values.push(Money::ZERO);
            }
            st.storage.save();
            push_projection(&w, &st);
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_delete_proj_column(move |idx| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let i = idx as usize;
            if i < st.storage.data.projection.columns.len() {
                st.storage.data.projection.columns.remove(i);
                for p in &mut st.storage.data.projection.brackets {
                    if i < p.values.len() {
                        p.values.remove(i);
                    }
                }
                st.storage.save();
                push_projection(&w, &st);
            }
        });
    }

    {
        let state_ref = state.clone();
        let ww = window.as_weak();
        window.on_toggle_proj_column_income(move |idx| {
            let Some(w) = ww.upgrade() else {
                return;
            };
            let mut st = lock(&state_ref);
            let i = idx as usize;
            if i < st.storage.data.projection.columns.len() {
                st.storage.data.projection.columns[i].is_income =
                    !st.storage.data.projection.columns[i].is_income;
                st.storage.save();
                push_projection(&w, &st);
            }
        });
    }
}

/// What a number field holds, accepting a decimal comma and thousands separators.
fn typed_number(text: &str) -> f64 {
    money::parse_number(text).unwrap_or(0.0)
}
