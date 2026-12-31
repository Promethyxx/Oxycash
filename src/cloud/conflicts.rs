// The tree of the values changed on two devices at once, and the choice between them.
use std::sync::{Arc, Mutex};

use serde_json::Value;
use slint::{ComponentHandle, Global, ModelRc, SharedString, VecModel};

use crate::cloud::merge::{Conflict, Step};
use crate::i18n::tr;
use crate::money::Money;
use crate::state::{AppState, lock};
use crate::years;
use crate::{AppWindow, ConflictRow, Conflicts};

struct Entry {
    doc: String,
    conflict: Conflict,
    /// From the root of the tree down to the value
    names: Vec<String>,
}

fn key_name(lang: &str, key: &str) -> String {
    let translation = match key {
        "JAN" => "jan",
        "FEB" => "feb",
        "MAR" => "mar",
        "APR" => "apr",
        "MAI" => "mai",
        "JUN" => "jun",
        "JUL" => "jul",
        "AUG" => "aug",
        "SEP" => "sep",
        "OCT" => "oct",
        "NOV" => "nov",
        "DEC" => "dec",
        "revenus" => "sec_income",
        "retraits" => "sec_withdrawals",
        "fixes" => "sec_fixed",
        "variables" => "sec_variable",
        "dettes" => "tab_debts",
        "epargne" => "tab_savings",
        "frais" => "tab_expenses",
        "rebates" => "tab_rebates",
        "holdings" => "tab_rates",
        "amount" => "rates_quantity",
        "categories" => "tab_categories",
        "viabilite" => "tab_projection",
        "vat" | "vat_rates" => "vat",
        "banque" => "col_bank",
        "cash" => "col_cash",
        "name" | "creancier" => "deb_name",
        "due" => "det_due",
        "doc_number" => "det_doc",
        "category" => "det_category",
        "solde" => "deb_total_due",
        "soldeOk" => "deb_negotiated",
        "date" => "deb_date",
        "etat" => "deb_status",
        "rate" => "deb_rate",
        "fee" => "deb_fee",
        "budget" => "mode_budget",
        other => return other.to_string(),
    };
    tr(lang, translation)
}

fn names(lang: &str, doc: &str, path: &[Step]) -> Vec<String> {
    let yearly = matches!(
        path.first(),
        Some(Step::Key(key)) if ["months", "frais", "rebates", "viabilite"].contains(&key.as_str())
    );
    let year = yearly.then(|| years::split_doc(doc).1.to_string());
    year.into_iter()
        .chain(path.iter().filter_map(|step| match step {
            Step::Key(key) if key == "months" => None,
            Step::Key(key) => Some(key_name(lang, key)),
            Step::Entry { name, .. } => Some(name.clone()),
        }))
        .collect()
}

/// The pending conflicts in the order of the tree.
fn entries(state: &AppState) -> Vec<Entry> {
    let lang = &state.storage.cfg.lang;
    let mut entries: Vec<Entry> = state
        .storage
        .pending_conflicts()
        .into_iter()
        .map(|(doc, conflict)| Entry {
            names: names(lang, &doc, &conflict.path),
            doc,
            conflict,
        })
        .collect();
    entries.sort_by(|a, b| a.names.cmp(&b.names));
    entries
}

fn shown(state: &AppState, value: Option<&Value>, date: u64) -> String {
    let lang = &state.storage.cfg.lang;
    let text = match value {
        None => return tr(lang, "cf_removed"),
        Some(Value::Number(n)) => n.as_f64().map(|n| format!("{n:.2}")),
        Some(Value::Bool(on)) => Some(if *on { "✓" } else { "✗" }.to_string()),
        Some(Value::String(text)) => Some(
            state
                .storage
                .data
                .categories
                .iter()
                .find(|c| c.id == *text)
                .map_or_else(|| text.clone(), |c| c.name.clone()),
        ),
        // A whole entry is summed up by its amount
        Some(Value::Object(entry)) => {
            let amount =
                |key: &str| Money::from(entry.get(key).and_then(Value::as_f64).unwrap_or(0.0));
            let total = if entry.contains_key("solde") {
                amount("solde")
            } else {
                amount("banque") + amount("cash")
            };
            Some(format!("{:.2}", total.to_f64()))
        }
        Some(_) => None,
    };
    let text = text.filter(|t| !t.is_empty()).unwrap_or_else(|| "—".into());
    let when = (date > 0)
        .then(|| i64::try_from(date).ok())
        .flatten()
        .and_then(|seconds| jiff::Timestamp::from_second(seconds).ok())
        .map(|time| {
            jiff::ZonedDateTime::new(time, jiff::tz::TimeZone::system())
                .strftime("%d.%m.%Y %H:%M")
                .to_string()
        });
    match when {
        Some(when) => format!("{text}  ·  {when}"),
        None => text,
    }
}

pub fn push(window: &AppWindow, state: &AppState) {
    let entries = entries(state);
    let mut rows = Vec::new();
    let mut above: &[String] = &[];
    for (index, entry) in entries.iter().enumerate() {
        let Some((leaf, parents)) = entry.names.split_last() else {
            continue;
        };
        let common = parents
            .iter()
            .zip(above)
            .take_while(|(a, b)| a == b)
            .count();
        for (depth, name) in parents.iter().enumerate().skip(common) {
            rows.push(ConflictRow {
                label: name.into(),
                depth: depth as i32,
                index: -1,
                ..Default::default()
            });
        }
        above = parents;
        let c = &entry.conflict;
        rows.push(ConflictRow {
            label: leaf.into(),
            depth: parents.len() as i32,
            index: index as i32,
            local: SharedString::from(shown(state, c.local.as_ref(), c.local_date)),
            remote: SharedString::from(shown(state, c.remote.as_ref(), c.remote_date)),
        });
    }
    let global = Conflicts::get(window);
    global.set_count(entries.len() as i32);
    global.set_rows(ModelRc::new(VecModel::from(rows)));
}

fn settle(
    window: &AppWindow,
    state: &Arc<Mutex<AppState>>,
    index: Option<usize>,
    from_server: bool,
) {
    let mut st = lock(state);
    if st.storage.syncing {
        return;
    }
    let picked: Vec<_> = entries(&st)
        .into_iter()
        .enumerate()
        .filter(|(i, _)| index.is_none_or(|wanted| wanted == *i))
        .map(|(_, e)| (e.doc, e.conflict))
        .collect();
    st.storage.settle(&picked, from_server);
    crate::cloud::sync::push_data(window, &mut st);
    push(window, &st);
}

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let global = Conflicts::get(window);
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_settle(move |index, from_server| {
            if let (Some(w), Ok(index)) = (weak.upgrade(), usize::try_from(index)) {
                settle(&w, &state, Some(index), from_server);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_settle_all(move |from_server| {
            if let Some(w) = weak.upgrade() {
                settle(&w, &state, None, from_server);
            }
        });
    }
}
