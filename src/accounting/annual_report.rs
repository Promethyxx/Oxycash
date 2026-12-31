//! The accounts of a financial year, as presented to a general assembly.
use std::collections::BTreeMap;

use crate::accounting::exercise::{carried, month_at, statement};
use crate::accounting::pdf::{self, Page};
use crate::error::Error;
use crate::i18n::tr;
use crate::model::{AppData, Line, fmt, fmt_sign};
use crate::money::Money;

const LEFT: f32 = 56.0;
const RIGHT: f32 = pdf::WIDTH - 56.0;
const TOP: f32 = pdf::HEIGHT - 60.0;
const BOTTOM: f32 = 60.0;

const KEYS: [&str; 14] = [
    "ex_report",
    "ex_opening_balance",
    "ex_income",
    "ex_spending",
    "ex_result",
    "ex_statement",
    "col_bank",
    "col_cash",
    "ex_receivables",
    "ex_debts",
    "ex_net",
    "ex_journal",
    "ex_signatures",
    "jr_cancelled",
];

struct Sheet {
    pages: Vec<Page>,
    page: Page,
    y: f32,
}

impl Sheet {
    fn space(&mut self, height: f32) {
        if self.y - height < BOTTOM {
            self.pages.push(std::mem::take(&mut self.page));
            self.y = TOP;
        }
        self.y -= height;
    }

    fn row(&mut self, label: &str, amount: &str, bold: bool) {
        self.space(16.0);
        let label: String = label.chars().take(70).collect();
        self.page.text(LEFT, self.y, 10.0, bold, &label);
        self.page.right(RIGHT, self.y, 10.0, bold, amount);
    }

    fn title(&mut self, text: &str) {
        self.space(30.0);
        self.page.text(LEFT, self.y, 13.0, true, text);
        self.space(6.0);
        self.page.line((LEFT, self.y), (RIGHT, self.y));
    }
}

/// A line that moved money, or was cancelled.
struct Entry {
    date: String,
    text: String,
    amount: Money,
}

pub fn build(
    data: &AppData,
    lang: &str,
    name: &str,
    shown: i16,
    exercise: i16,
) -> Result<Vec<u8>, Error> {
    // The fonts of the document cannot write every script
    let lang = if KEYS.iter().all(|key| pdf::printable(&tr(lang, key))) {
        lang
    } else {
        "en"
    };
    let books = &data.books;
    let uncategorized = tr(lang, "ex_other");
    let category = |line: &Line| {
        data.categories
            .iter()
            .find(|c| c.id == data.line_category(line))
            .map_or_else(|| uncategorized.clone(), |c| c.name.clone())
    };

    let mut income: BTreeMap<String, Money> = BTreeMap::new();
    let mut spending: BTreeMap<String, Money> = BTreeMap::new();
    let mut journal: Vec<Entry> = Vec::new();
    for at in books.months_of(exercise) {
        let Some(month) = month_at(data, shown, at) else {
            continue;
        };
        let sections = [
            (&month.income, true),
            (&month.fixed, false),
            (&month.variables, false),
        ];
        for (lines, is_income) in sections {
            for line in lines.iter().filter(|l| !l.paid().is_zero()) {
                let totals = if is_income {
                    &mut income
                } else {
                    &mut spending
                };
                *totals.entry(category(line)).or_default() += line.paid();
                for payment in &line.payments {
                    journal.push(Entry {
                        date: payment.date.clone(),
                        text: [line.name.as_str(), line.doc_number.as_str()].join(" "),
                        amount: if is_income {
                            payment.amount
                        } else {
                            Money::ZERO - payment.amount
                        },
                    });
                }
            }
        }
        for trace in &month.cancelled {
            journal.push(Entry {
                date: trace.date.clone(),
                text: format!("{} ({})", trace.line.name, tr(lang, "jr_cancelled")),
                amount: Money::ZERO,
            });
        }
    }
    journal.sort_by(|a, b| a.date.cmp(&b.date));

    let mut sheet = Sheet {
        pages: Vec::new(),
        page: Page::default(),
        y: TOP,
    };
    sheet.page.text(LEFT, sheet.y, 18.0, true, name);
    sheet.space(22.0);
    let title = format!(
        "{} {}",
        tr(lang, "ex_report"),
        books.exercise_label(exercise)
    );
    sheet.page.text(LEFT, sheet.y, 12.0, false, &title);
    if let Some(closed) = books.closed_on(exercise) {
        sheet.space(16.0);
        let text = format!("{} {closed}", tr(lang, "ex_closed"));
        sheet.page.text(LEFT, sheet.y, 10.0, false, &text);
    }

    let opening = books
        .months_of(exercise)
        .next()
        .and_then(|first| carried(data, shown, first))
        .unwrap_or_default();
    sheet.space(12.0);
    sheet.row(
        &tr(lang, "ex_opening_balance"),
        &fmt_sign(opening.total()),
        true,
    );
    let mut totals = [Money::ZERO; 2];
    for (index, (key, rows)) in [("ex_income", &income), ("ex_spending", &spending)]
        .into_iter()
        .enumerate()
    {
        sheet.title(&tr(lang, key));
        for (label, amount) in rows {
            sheet.row(label, &fmt(*amount), false);
            totals[index] += *amount;
        }
        sheet.row("Total", &fmt(totals[index]), true);
    }
    sheet.space(8.0);
    sheet.row(
        &tr(lang, "ex_result"),
        &fmt_sign(totals[0] - totals[1]),
        true,
    );

    let end = statement(data, shown, exercise);
    sheet.title(&tr(lang, "ex_statement"));
    sheet.row(&tr(lang, "col_bank"), &fmt_sign(end.funds.bank), false);
    sheet.row(&tr(lang, "col_cash"), &fmt_sign(end.funds.cash), false);
    sheet.row(&tr(lang, "ex_receivables"), &fmt(end.receivables), false);
    sheet.row(&tr(lang, "ex_debts"), &fmt(end.debts), false);
    sheet.row(&tr(lang, "ex_net"), &fmt_sign(end.net()), true);

    sheet.space(60.0);
    sheet
        .page
        .text(LEFT, sheet.y, 10.0, false, &tr(lang, "ex_signatures"));

    sheet.title(&tr(lang, "ex_journal"));
    for entry in &journal {
        let amount = if entry.amount.is_zero() {
            "-".to_string()
        } else {
            fmt_sign(entry.amount)
        };
        sheet.row(&format!("{}  {}", entry.date, entry.text), &amount, false);
    }

    sheet.pages.push(sheet.page);
    pdf::document(sheet.pages)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_a_readable_document() -> Result<(), Error> {
        let mut data = AppData::new_empty();
        let month = data.months.entry("JAN".into()).or_default();
        for index in 0..80 {
            month.income.push(Line {
                name: format!("Fee {index}"),
                payments: vec![crate::model::Payment {
                    date: "2026-01-02".into(),
                    amount: 10.0.into(),
                    quick: false,
                    bank_id: String::new(),
                }],
                ..Line::default()
            });
        }
        for lang in ["fr", "ja"] {
            let bytes = build(&data, lang, "Club", 2026, 2026)?;
            let read =
                lopdf::Document::load_mem(&bytes).map_err(|e| Error::Message(e.to_string()))?;
            assert!(read.get_pages().len() > 1);
        }
        Ok(())
    }
}
