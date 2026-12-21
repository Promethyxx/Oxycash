// The editable sheets of the XLSX export, one for each part of the app, which can be read back.
use rust_xlsxwriter::{Format, Workbook, XlsxError};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::model::{AppData, Debt, MONTHS, ProjectionColumn};
use crate::money::Money;

pub const META: &str = "_oxycash";
pub const VERSION: u32 = 1;
pub const SECTIONS: [&str; 4] = ["income", "withdrawals", "fixed", "variables"];
const MONTH_KEYS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "mai", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const YES: &str = "x";
/// A cell of a spreadsheet holds 32767 characters at most
const CHUNK: usize = 30_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Text(String),
    Number(f64),
}

impl From<&str> for Cell {
    fn from(text: &str) -> Self {
        Cell::Text(text.to_string())
    }
}

impl From<String> for Cell {
    fn from(text: String) -> Self {
        Cell::Text(text)
    }
}

impl From<Money> for Cell {
    fn from(amount: Money) -> Self {
        Cell::Number(amount.to_f64())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Month(usize),
    Payments,
    Debts,
    Invoices,
    Notes,
    Savings,
    Polls,
    Wishlists,
    Expenses,
    Projection,
    Rebates,
    Categories,
    VatRates,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sheet {
    pub kind: Kind,
    pub title: String,
    pub headers: Vec<String>,
    /// Trailing columns holding identifiers, not shown
    pub hidden: usize,
}

#[derive(Debug, Clone)]
pub struct Table {
    pub sheet: Sheet,
    pub rows: Vec<Vec<Cell>>,
}

/// The words the cells are written with, kept in the file so that it can be read in any language
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Words {
    pub months: Vec<String>,
    pub sections: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Meta {
    pub version: u32,
    pub year: i16,
    pub words: Words,
    pub sheets: Vec<Sheet>,
}

pub fn words(lang: &str) -> Words {
    Words {
        months: MONTH_KEYS.iter().map(|key| tr(lang, key)).collect(),
        sections: ["sec_income", "sec_withdrawals", "sec_fixed", "sec_variable"]
            .iter()
            .map(|key| tr(lang, key))
            .collect(),
    }
}

/// A name a spreadsheet accepts and that no other sheet carries
pub fn sheet_name(wanted: &str, taken: &mut Vec<String>) -> String {
    let clean: String = wanted
        .chars()
        .map(|c| if "[]:*?/\\'".contains(c) { ' ' } else { c })
        .take(26)
        .collect();
    let mut name = clean.clone();
    let mut n = 1;
    while name.to_lowercase() == META || taken.contains(&name.to_lowercase()) {
        n += 1;
        name = format!("{clean} ({n})");
    }
    taken.push(name.to_lowercase());
    name
}

fn flag(on: bool) -> Cell {
    Cell::from(if on { YES } else { "" })
}

fn month_word(words: &Words, key: &str) -> String {
    MONTHS
        .iter()
        .position(|m| *m == key)
        .and_then(|i| words.months.get(i))
        .map_or_else(|| key.to_string(), String::clone)
}

/// The data needs its identifiers, see `AppData::assign_ids`
pub fn tables(data: &AppData, words: &Words, lang: &str) -> Vec<Table> {
    let mut out = Vec::new();
    let mut taken = Vec::new();
    let mut push = |kind, title: String, headers: &[String], hidden: &[&str], rows| {
        let mut all = headers.to_vec();
        all.extend(hidden.iter().map(|h| h.to_string()));
        out.push(Table {
            sheet: Sheet {
                kind,
                title: sheet_name(&title, &mut taken),
                headers: all,
                hidden: hidden.len(),
            },
            rows,
        });
    };
    let heads = |keys: &[&str]| -> Vec<String> { keys.iter().map(|k| tr(lang, k)).collect() };

    let mut payments = Vec::new();
    for (i, key) in MONTHS.iter().enumerate() {
        let mut rows = Vec::new();
        for (section, title) in SECTIONS.iter().zip(&words.sections) {
            let lines = data.months.get(*key).map(|m| m.section(section));
            for line in lines.into_iter().flatten() {
                rows.push(vec![
                    title.as_str().into(),
                    line.name.as_str().into(),
                    data.category_name(&line.category).into(),
                    line.bank.into(),
                    line.cash.into(),
                    line.due.as_str().into(),
                    line.doc_number.as_str().into(),
                    line.id.as_str().into(),
                ]);
                for (n, payment) in line.payments.iter().enumerate() {
                    payments.push(vec![
                        month_word(words, key).into(),
                        line.name.as_str().into(),
                        payment.date.as_str().into(),
                        payment.amount.into(),
                        line.id.as_str().into(),
                        Cell::Number(n as f64),
                    ]);
                }
            }
        }
        push(
            Kind::Month(i),
            month_word(words, key),
            &heads(&[
                "reg_section",
                "deb_name",
                "det_category",
                "col_bank",
                "col_cash",
                "det_due",
                "det_doc",
            ]),
            &["id"],
            rows,
        );
    }
    push(
        Kind::Payments,
        tr(lang, "tab_journal"),
        &heads(&["tut_2_title", "deb_name", "reg_date", "reg_amount"]),
        &["id", "n"],
        payments,
    );

    for (kind, receivable, title, date) in [
        (Kind::Debts, false, "tab_debts", "deb_date"),
        (Kind::Invoices, true, "tab_invoices", "inv_due"),
    ] {
        let rows = data
            .debts
            .iter()
            .filter(|d| d.receivable == receivable)
            .map(debt_row)
            .collect();
        push(
            kind,
            tr(lang, title),
            &heads(&[
                "wb_creditor",
                "deb_name",
                "deb_due",
                "deb_negotiated",
                "deb_status",
                "deb_pursuit",
                date,
                "deb_rate",
                "deb_fee",
            ]),
            &["id"],
            rows,
        );
    }
    let notes = data
        .debts
        .iter()
        .flat_map(|debt| {
            debt.notes.iter().map(|note| {
                vec![
                    debt.creditor.as_str().into(),
                    note.label.as_str().into(),
                    note.value.as_str().into(),
                    debt.id.as_str().into(),
                ]
            })
        })
        .collect();
    push(
        Kind::Notes,
        tr(lang, "deb_notes"),
        &heads(&["wb_creditor", "reg_label", "wb_value"]),
        &["id"],
        notes,
    );

    let mut savings = Vec::new();
    for project in &data.savings.savings {
        savings.push(vec![
            project.label.as_str().into(),
            "".into(),
            project.saved.into(),
            project.target.into(),
            project.id.as_str().into(),
            "".into(),
        ]);
        for row in &project.rows {
            savings.push(vec![
                project.label.as_str().into(),
                row.name.as_str().into(),
                row.saved.into(),
                row.target.into(),
                project.id.as_str().into(),
                row.id.as_str().into(),
            ]);
        }
    }
    push(
        Kind::Savings,
        tr(lang, "tab_savings"),
        &heads(&["wb_project", "deb_name", "wb_saved", "wb_goal"]),
        &["project", "id"],
        savings,
    );
    let polls = data
        .savings
        .polls
        .iter()
        .map(|poll| {
            vec![
                poll.name.as_str().into(),
                poll.total.into(),
                poll.goal.into(),
                poll.id.as_str().into(),
            ]
        })
        .collect();
    push(
        Kind::Polls,
        tr(lang, "wb_polls"),
        &heads(&["deb_name", "exp_total", "wb_goal"]),
        &["id"],
        polls,
    );
    let mut wishes = Vec::new();
    for list in &data.savings.wishlists {
        wishes.push(vec![
            list.label.as_str().into(),
            "".into(),
            "".into(),
            "".into(),
            list.id.as_str().into(),
            "".into(),
        ]);
        for item in &list.items {
            wishes.push(vec![
                list.label.as_str().into(),
                item.name.as_str().into(),
                item.price.into(),
                item.url.as_str().into(),
                list.id.as_str().into(),
                item.id.as_str().into(),
            ]);
        }
    }
    push(
        Kind::Wishlists,
        tr(lang, "wb_wishlists"),
        &heads(&["wb_list", "deb_name", "wb_price", "wb_link"]),
        &["list", "id"],
        wishes,
    );

    let expenses = [
        &data.expenses.fixed,
        &data.expenses.occasional,
        &data.expenses.withdrawals,
    ]
    .into_iter()
    .zip([2usize, 3, 1])
    .flat_map(|(entries, section)| {
        entries.iter().map(move |entry| {
            let mut row: Vec<Cell> = vec![
                words
                    .sections
                    .get(section)
                    .cloned()
                    .unwrap_or_default()
                    .into(),
                entry.name.as_str().into(),
            ];
            row.extend(entry.monthly.iter().map(|v| Cell::from(*v)));
            row
        })
    })
    .collect();
    let mut headers = heads(&["reg_section", "deb_name"]);
    headers.extend(words.months.iter().cloned());
    push(
        Kind::Expenses,
        tr(lang, "tab_expenses"),
        &headers,
        &[],
        expenses,
    );

    let projection = &data.projection;
    let rows = projection
        .columns
        .iter()
        .enumerate()
        .map(|(i, column)| projection_row(i, column, projection))
        .collect();
    let mut headers = heads(&[
        "deb_name",
        "sec_income",
        "wb_percent",
        "proj_step",
        "proj_amount",
    ]);
    headers.extend((1..=projection.brackets.len()).map(|n| n.to_string()));
    push(
        Kind::Projection,
        tr(lang, "tab_projection"),
        &headers,
        &["n"],
        rows,
    );

    let rebates = data
        .rebates
        .iter()
        .map(|rule| {
            let section = SECTIONS.iter().position(|s| *s == rule.section);
            vec![
                rule.name.as_str().into(),
                section
                    .and_then(|i| words.sections.get(i).cloned())
                    .unwrap_or_else(|| rule.section.clone())
                    .into(),
                flag(rule.refund),
                Cell::Number(rule.value),
                flag(rule.percent),
                Cell::Number(f64::from(rule.freq)),
                month_word(words, &rule.start).into(),
                rule.id.as_str().into(),
            ]
        })
        .collect();
    push(
        Kind::Rebates,
        tr(lang, "tab_rebates"),
        &heads(&[
            "deb_name",
            "reg_section",
            "reb_refund",
            "reg_amount",
            "wb_percent",
            "wb_every",
            "deb_start",
        ]),
        &["id"],
        rebates,
    );

    let categories = data
        .categories
        .iter()
        .map(|category| {
            let vat = data.vat_rates.iter().find(|r| r.id == category.vat);
            vec![
                category.name.as_str().into(),
                category.budget.into(),
                vat.map_or("", |r| r.name.as_str()).into(),
                category.id.as_str().into(),
            ]
        })
        .collect();
    push(
        Kind::Categories,
        tr(lang, "tab_categories"),
        &heads(&["deb_name", "mode_budget", "vat"]),
        &["id"],
        categories,
    );
    let rates = data
        .vat_rates
        .iter()
        .map(|rate| {
            vec![
                rate.name.as_str().into(),
                Cell::Number(f64::from(rate.bp) / 100.0),
                rate.id.as_str().into(),
            ]
        })
        .collect();
    push(
        Kind::VatRates,
        tr(lang, "vat"),
        &heads(&["deb_name", "wb_percent"]),
        &["id"],
        rates,
    );
    out
}

fn debt_row(debt: &Debt) -> Vec<Cell> {
    vec![
        debt.creditor.as_str().into(),
        debt.rep.as_str().into(),
        debt.balance.into(),
        debt.balance_ok.into(),
        debt.status.as_str().into(),
        debt.pursuit.as_str().into(),
        debt.date.as_str().into(),
        Cell::Number(debt.rate),
        debt.fee.into(),
        debt.id.as_str().into(),
    ]
}

/// One row for each column of the projection, its brackets side by side
fn projection_row(
    i: usize,
    column: &ProjectionColumn,
    projection: &crate::model::ProjectionConfig,
) -> Vec<Cell> {
    let mut row = vec![
        column.name.as_str().into(),
        flag(column.is_income),
        flag(column.delta_type == "pct"),
        Cell::Number(column.delta_val),
        column.value.into(),
    ];
    row.extend(
        projection
            .brackets
            .iter()
            .map(|b| Cell::from(b.values.get(i).copied().unwrap_or_default())),
    );
    row.push(Cell::Number(i as f64));
    row
}

/// The editable sheets, then a hidden one with a full copy of the data
pub fn write(book: &mut Workbook, data: &AppData, lang: &str, year: i16) -> Result<(), XlsxError> {
    let mut data = data.clone();
    data.assign_ids();
    let words = words(lang);
    let tables = tables(&data, &words, lang);
    let head = Format::new().set_bold();
    let money = Format::new().set_num_format("#,##0.00");
    for table in &tables {
        let sheet = book.add_worksheet().set_name(&table.sheet.title)?;
        for (c, label) in table.sheet.headers.iter().enumerate() {
            sheet.write_with_format(0, c as u16, label, &head)?;
            sheet.set_column_width(c as u16, if c < 3 { 24 } else { 14 })?;
        }
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let (r, c) = (r as u32 + 1, c as u16);
                match cell {
                    Cell::Text(text) => sheet.write_string(r, c, text)?,
                    Cell::Number(value) => sheet.write_with_format(r, c, *value, &money)?,
                };
            }
        }
        let columns = table.sheet.headers.len();
        for c in columns - table.sheet.hidden..columns {
            sheet.set_column_hidden(c as u16)?;
        }
        sheet.set_freeze_panes(1, 0)?;
    }
    let meta = Meta {
        version: VERSION,
        year,
        words,
        sheets: tables.into_iter().map(|t| t.sheet).collect(),
    };
    let sheet = book.add_worksheet().set_name(META)?;
    sheet.set_hidden(true);
    for (column, text) in [
        serde_json::to_string(&meta).unwrap_or_default(),
        data.to_json(),
    ]
    .iter()
    .enumerate()
    {
        let chars: Vec<char> = text.chars().collect();
        for (r, chunk) in chars.chunks(CHUNK).enumerate() {
            sheet.write_string(r as u32, column as u16, chunk.iter().collect::<String>())?;
        }
    }
    Ok(())
}
