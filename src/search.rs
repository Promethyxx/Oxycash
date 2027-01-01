// Looks for a line in every month of every year.
use std::sync::Arc;
use std::sync::Mutex;

use slint::{ComponentHandle, Global, ModelRc, VecModel};

use crate::i18n::tr;
use crate::model::{AppData, Line, MONTHS, fmt};
use crate::money::Money;
use crate::state::{AppState, lock};
use crate::ui_helpers::month_key_to_tab;
use crate::{AppWindow, Search, SearchRow};

const MOST: usize = 200;

struct Hit<'a> {
    year: i16,
    month: &'static str,
    line: &'a Line,
}

fn matches(line: &Line, wanted: &str) -> bool {
    let amount = wanted
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .map(Money::from);
    line.name.to_lowercase().contains(wanted)
        || amount.is_some_and(|a| a == line.budget_total() || a == line.paid())
}

/// The newest first. `shown` is the year whose months are on screen.
fn find<'a>(data: &'a AppData, shown: i16, query: &str) -> Vec<Hit<'a>> {
    let wanted = query.trim().to_lowercase();
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut years: Vec<_> = data.other_months.iter().map(|(y, m)| (*y, m)).collect();
    years.retain(|(year, _)| *year != shown);
    years.push((shown, &data.months));
    years.sort_by_key(|(year, _)| std::cmp::Reverse(*year));

    let mut hits = Vec::new();
    for (year, months) in years {
        for key in MONTHS.iter().rev() {
            let Some(month) = months.get(*key) else {
                continue;
            };
            let lines = [
                &month.income,
                &month.withdrawals,
                &month.fixed,
                &month.variables,
            ];
            for line in lines.into_iter().flatten() {
                if matches(line, &wanted) {
                    hits.push(Hit {
                        year,
                        month: key,
                        line,
                    });
                    if hits.len() == MOST {
                        return hits;
                    }
                }
            }
        }
    }
    hits
}

fn run(window: &AppWindow, state: &AppState, query: &str) {
    let lang = &state.storage.cfg.lang;
    let currency = &state.storage.cfg.currency;
    let rows: Vec<SearchRow> = find(&state.storage.data, state.storage.cfg.year, query)
        .into_iter()
        .map(|hit| SearchRow {
            name: hit.line.name.as_str().into(),
            when: format!("{} {}", tr(lang, &hit.month.to_lowercase()), hit.year).into(),
            amount: format!("{} {currency}", fmt(hit.line.budget_total())).into(),
            year: hit.year.into(),
            month: hit.month.into(),
        })
        .collect();
    Search::get(window).set_rows(ModelRc::new(VecModel::from(rows)));
}

pub fn register(window: &AppWindow, state: &Arc<Mutex<AppState>>) {
    let global = Search::get(window);
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_run(move |query| {
            if let Some(w) = weak.upgrade() {
                run(&w, &lock(&state), &query);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        global.on_pick(move |year, month| {
            let (Some(w), Ok(year)) = (weak.upgrade(), i16::try_from(year)) else {
                return;
            };
            let other = {
                let mut st = lock(&state);
                let other = year != st.storage.cfg.year;
                if other {
                    st.storage.switch_year(year);
                }
                other
            };
            if other {
                crate::callbacks::sync::refresh(&w, &state, None);
            }
            w.invoke_tab_changed(month_key_to_tab(&month));
            Search::get(&w).set_open(false);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_found_by_name_or_amount_newest_first() {
        let mut data = AppData::default();
        let mut rent = Line::new("Rent");
        rent.bank = 1200.0.into();
        let month = data.months.entry("FEB".into()).or_default();
        month.fixed.push(rent.clone());
        let mut before = std::collections::HashMap::new();
        let month: &mut crate::model::Month = before.entry("MAI".into()).or_default();
        month.variables.push(rent);
        data.other_months.insert(2026, before);

        let found = |query| {
            find(&data, 2027, query)
                .iter()
                .map(|hit| (hit.year, hit.month))
                .collect::<Vec<_>>()
        };
        assert_eq!(found("ren"), [(2027, "FEB"), (2026, "MAI")]);
        assert_eq!(found("1200").len(), 2);
        assert!(found("").is_empty());
        assert!(found("car").is_empty());
    }
}
