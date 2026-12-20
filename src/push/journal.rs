use slint::{ModelRc, VecModel};

use crate::i18n::tr;
use crate::model::{AppData, Line, MONTHS, fmt};
use crate::money::Money;
use crate::state::AppState;
use crate::{AppWindow, JournalRow};

const MONTH_KEYS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "mai", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub month: String,
    pub name: String,
    pub detail: String,
    pub amount: Money,
    pub income: bool,
    pub settled: bool,
}

fn matches(entry: &Entry, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [&entry.month, &entry.name, &entry.detail]
            .iter()
            .any(|text| text.to_lowercase().contains(&query))
}

pub fn entries(
    data: &AppData,
    lang: &str,
    query: &str,
    income: bool,
    expenses: bool,
) -> Vec<Entry> {
    let mut found = Vec::new();
    for (i, key) in MONTHS.iter().enumerate() {
        let Some(month) = data.months.get(*key) else {
            continue;
        };
        let label: String = tr(lang, MONTH_KEYS[i]).chars().take(3).collect();
        let sections: [(&[Line], bool); 3] = [
            (&month.income, true),
            (&month.fixed, false),
            (&month.variables, false),
        ];
        for (lines, is_income) in sections {
            if (is_income && !income) || (!is_income && !expenses) {
                continue;
            }
            for line in lines {
                let (bank, cash) = line.budget();
                let category = data
                    .categories
                    .iter()
                    .find(|c| c.id == data.line_category(line))
                    .map_or("", |c| c.name.as_str());
                let detail = [category, line.doc_number.as_str(), line.due.as_str()]
                    .iter()
                    .filter(|part| !part.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" · ");
                let entry = Entry {
                    month: label.clone(),
                    name: line.name.clone(),
                    detail,
                    amount: bank + cash,
                    income: is_income,
                    settled: line.settled(),
                };
                if matches(&entry, query) {
                    found.push(entry);
                }
            }
        }
    }
    found
}

pub fn push_journal(
    window: &AppWindow,
    state: &AppState,
    query: &str,
    income: bool,
    expenses: bool,
) {
    let cfg = &state.storage.cfg;
    let found = entries(&state.storage.data, &cfg.lang, query, income, expenses);
    let total = |wanted: bool| -> Money {
        found
            .iter()
            .filter(|e| e.income == wanted)
            .map(|e| e.amount)
            .sum()
    };
    window.set_journal_income(format!("{} {}", fmt(total(true)), cfg.currency).into());
    window.set_journal_expenses(format!("{} {}", fmt(total(false)), cfg.currency).into());
    let rows: Vec<JournalRow> = found
        .into_iter()
        .map(|e| JournalRow {
            month: e.month.into(),
            name: e.name.into(),
            detail: e.detail.into(),
            amount: fmt(e.amount).into(),
            income: e.income,
            settled: e.settled,
        })
        .collect();
    window.set_journal_rows(ModelRc::new(VecModel::from(rows)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_journal_filters_by_kind_and_text() {
        let mut data = AppData::new_empty();
        let month = data.months.entry("JAN".to_string()).or_default();
        month.income.push(Line {
            name: "Invoice Acme".into(),
            bank: 100.0.into(),
            ..Line::default()
        });
        month.fixed.push(Line {
            name: "Rent".into(),
            bank: 40.0.into(),
            ..Line::default()
        });
        assert_eq!(entries(&data, "en", "", true, true).len(), 2);
        assert_eq!(entries(&data, "en", "", true, false).len(), 1);
        assert_eq!(entries(&data, "en", "rent", true, true).len(), 1);
        assert_eq!(entries(&data, "en", "jan", true, true).len(), 2);
        assert!(entries(&data, "en", "zzz", true, true).is_empty());
    }
}
