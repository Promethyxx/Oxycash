// Bank statements: read OFX, CSV or XLSX, then file each operation into its month.
use std::collections::HashMap;
use std::io::Cursor;

use calamine::{Data, Reader, Xlsx};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::model::{AppData, Line, Payment, Section, month_of, year_of};
use crate::money::{Money, parse_number};

const LABEL_LENGTH: usize = 60;

#[derive(Debug, Clone, PartialEq)]
pub struct Operation {
    pub date: Date,
    pub label: String,
    /// Negative for money going out
    pub amount: Money,
    pub id: String,
    /// Identifier given by versions that left the account out, when it differs
    pub former_id: String,
}

#[derive(Debug, Clone, Default)]
pub struct Table {
    /// IBAN written above the headers, empty without one
    pub account: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

pub enum Statement {
    /// A format that says what each value is
    Operations(Vec<Operation>),
    /// Columns that the user has to point out
    Table(Table),
}

/// Which column holds what. Amounts are in one signed column, or split in two.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Columns {
    pub date: Option<usize>,
    pub label: Option<usize>,
    pub amount: Option<usize>,
    pub debit: Option<usize>,
    pub credit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Already there
    Duplicate,
    /// Belongs to another year than the shown one
    OtherYear,
    /// Pays the planned line of this name
    Pays { month: &'static str, line: String },
    Adds {
        month: &'static str,
        section: Section,
    },
}

pub fn read(file: &str, bytes: &[u8]) -> Option<Statement> {
    let extension = file.rsplit('.').next().unwrap_or_default().to_lowercase();
    let statement = match extension.as_str() {
        "xlsx" | "xlsm" => Statement::Table(table(sheet(bytes)?)?),
        "xml" => Statement::Operations(crate::accounting::camt::read(&decode(bytes))),
        "ofx" | "qfx" => Statement::Operations(ofx(&decode(bytes))),
        _ => Statement::Table(table(csv(&decode(bytes)))?),
    };
    match &statement {
        Statement::Operations(list) if list.is_empty() => None,
        _ => Some(statement),
    }
}

/// UTF-8, or else the Western encoding banks still write.
fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.trim_start_matches('\u{feff}').to_string(),
        Err(_) => bytes.iter().map(|&b| char::from(b)).collect(),
    }
}

pub(crate) fn identifier(parts: &[&str]) -> String {
    let digest = Sha256::digest(parts.join("\u{1f}").as_bytes());
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn label_of(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").chars().take(LABEL_LENGTH).collect()
}

pub fn parse_date(text: &str) -> Option<Date> {
    let day_part = text.trim().split([' ', 'T']).next()?;
    let parts: Vec<&str> = day_part.split(['-', '.', '/']).collect();
    let number = |part: &str| part.parse::<i16>().ok();
    let (year, month, day) = match parts.as_slice() {
        [y, m, d] if y.len() == 4 => (number(y)?, number(m)?, number(d)?),
        [a, b, y] => {
            let year = number(y)?;
            let year = if y.len() == 2 { 2000 + year } else { year };
            let (a, b) = (number(a)?, number(b)?);
            // Day first, unless only the American order makes sense
            if b > 12 { (year, a, b) } else { (year, b, a) }
        }
        _ => return None,
    };
    Date::new(year, i8::try_from(month).ok()?, i8::try_from(day).ok()?).ok()
}

pub fn parse_amount(text: &str) -> Option<Money> {
    let mut kept: String = text
        .chars()
        .filter(|c| c.is_ascii_digit() || ['.', ',', '-', '(', ')'].contains(c))
        .collect();
    let negative = kept.starts_with('-') || kept.ends_with('-') || kept.starts_with('(');
    kept.retain(|c| !['-', '(', ')'].contains(&c));
    let decimal = kept.rfind(['.', ',']).filter(|&at| {
        let mark = kept[at..].chars().next();
        let repeated = kept.matches(|c| Some(c) == mark).count() > 1;
        let mixed = kept.contains('.') && kept.contains(',');
        // A lone comma before three digits separates thousands
        let thousands = mark == Some(',') && !mixed && kept.len() - at == 4;
        !repeated && !thousands
    });
    let digits: String = kept
        .char_indices()
        .filter_map(|(i, c)| match c {
            '0'..='9' => Some(c),
            _ => (Some(i) == decimal).then_some('.'),
        })
        .collect();
    let value = parse_number(&digits)?;
    Some(Money::from(if negative { -value } else { value }))
}

fn is_iban(text: &str) -> bool {
    let bytes = text.as_bytes();
    let shaped = bytes.len() >= 15
        && bytes[..2].iter().all(u8::is_ascii_uppercase)
        && bytes[2..4].iter().all(u8::is_ascii_digit)
        && bytes.iter().all(u8::is_ascii_alphanumeric);
    shaped
        && bytes[4..].iter().chain(&bytes[..4]).fold(0u32, |rest, &b| {
            let value = char::from(b).to_digit(36).unwrap_or_default();
            (rest * if value > 9 { 100 } else { 10 } + value) % 97
        }) == 1
}

/// The first IBAN of a cell, spaces allowed.
fn iban(text: &str) -> Option<String> {
    let joined: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    (0..joined.len()).find_map(|start| {
        (15..=34)
            .rev()
            .filter_map(|length| joined.get(start..start + length))
            .find(|part| is_iban(part))
            .map(str::to_string)
    })
}

/// The identifier within an account, and the one without it that older payments carry.
fn scoped(account: &str, parts: &[&str]) -> (String, String) {
    let plain = identifier(parts);
    if account.is_empty() {
        return (plain, String::new());
    }
    let mut all = vec![account];
    all.extend_from_slice(parts);
    (identifier(&all), plain)
}

fn tag(block: &str, name: &str) -> Option<String> {
    let open = format!("<{name}>");
    let start = block.to_ascii_uppercase().find(&open)? + open.len();
    let rest = &block[start..];
    let value = rest[..rest.find(['<', '\r', '\n']).unwrap_or(rest.len())].trim();
    (!value.is_empty()).then(|| {
        value
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&amp;", "&")
    })
}

fn ofx(text: &str) -> Vec<Operation> {
    let account = tag(text, "ACCTID").unwrap_or_default();
    let upper = text.to_ascii_uppercase();
    let mut starts: Vec<usize> = upper.match_indices("<STMTTRN>").map(|(i, _)| i).collect();
    starts.push(text.len());
    starts
        .windows(2)
        .filter_map(|pair| {
            let block = &text[pair[0]..pair[1]];
            let posted = tag(block, "DTPOSTED")?;
            let day = posted.get(..8)?;
            let date = parse_date(&format!(
                "{}-{}-{}",
                day.get(..4)?,
                day.get(4..6)?,
                day.get(6..)?
            ))?;
            let amount = parse_amount(&tag(block, "TRNAMT")?)?;
            let label = label_of(
                &tag(block, "NAME")
                    .or_else(|| tag(block, "MEMO"))
                    .unwrap_or_default(),
            );
            let (id, former_id) = match tag(block, "FITID") {
                Some(fit) => (identifier(&[&account, &fit]), String::new()),
                None => scoped(
                    &account,
                    &[&date.to_string(), &format!("{:?}", amount), &label],
                ),
            };
            Some(Operation {
                date,
                label,
                amount,
                id,
                former_id,
            })
        })
        .collect()
}

fn split_csv(text: &str, separator: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if cell.trim().is_empty() => quoted = true,
            c if c == separator && !quoted => row.push(std::mem::take(&mut cell)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            '\r' if !quoted => {}
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

fn is_data(row: &[String]) -> bool {
    row.iter().any(|c| parse_date(c).is_some())
        && row
            .iter()
            .any(|c| parse_date(c).is_none() && parse_amount(c).is_some())
}

/// The separator that makes the most cells of the operation lines.
fn csv(text: &str) -> Vec<Vec<String>> {
    [';', '\t', ',']
        .into_iter()
        .map(|separator| split_csv(text, separator))
        .max_by_key(|rows| {
            rows.iter()
                .filter(|row| is_data(row))
                .map(Vec::len)
                .sum::<usize>()
        })
        .unwrap_or_default()
}

fn sheet(bytes: &[u8]) -> Option<Vec<Vec<String>>> {
    let mut book = Xlsx::new(Cursor::new(bytes)).ok()?;
    let range = book.worksheet_range_at(0)?.ok()?;
    let text = |cell: &Data| match cell {
        Data::DateTime(time) => {
            let (year, month, day, ..) = time.to_ymd_hms_milli();
            format!("{year:04}-{month:02}-{day:02}")
        }
        Data::Float(value) => format!("{value:.2}"),
        other => other.to_string(),
    };
    Some(
        range
            .rows()
            .map(|row| row.iter().map(text).collect())
            .collect(),
    )
}

/// Banks write a preamble: the headers are the last full line before the first operation.
fn table(mut rows: Vec<Vec<String>>) -> Option<Table> {
    let first = rows.iter().position(|row| is_data(row))?;
    let header = rows[..first]
        .iter()
        .rposition(|row| row.iter().filter(|c| !c.trim().is_empty()).count() >= 2);
    let body = rows.split_off(first);
    let account = rows
        .iter()
        .flatten()
        .find_map(|cell| iban(cell))
        .unwrap_or_default();
    let width = body.iter().map(Vec::len).max().unwrap_or_default();
    let mut headers = header.map(|i| rows.swap_remove(i)).unwrap_or_default();
    headers.resize(width, String::new());
    for (i, name) in headers.iter_mut().enumerate() {
        *name = name.trim().to_string();
        if name.is_empty() {
            *name = format!("#{}", i + 1);
        }
    }
    Some(Table {
        account,
        headers,
        rows: body,
    })
}

/// What a file of the same bank is recognised by.
pub fn signature(table: &Table) -> String {
    identifier(&[&table.headers.join(";")])
}

pub fn guess(table: &Table) -> Columns {
    let find = |words: &[&str]| {
        words.iter().find_map(|word| {
            table
                .headers
                .iter()
                .position(|h| h.to_lowercase().contains(word))
        })
    };
    let amount = find(&["amount", "montant", "betrag", "importo", "importe"]);
    let mut columns = Columns {
        date: find(&["date", "datum", "data", "fecha"]),
        label: find(&[
            "libell",
            "description",
            "label",
            "text",
            "avis",
            "payee",
            "name",
            "desc",
            "concept",
        ]),
        amount,
        debit: find(&["debit", "débit", "belastung", "addebito", "lastschrift"]),
        credit: find(&["credit", "crédit", "gutschrift", "accredito"]),
    };
    if columns.debit.is_some() && columns.credit.is_some() {
        columns.amount = None;
    }
    // Without telling headers, the content still says where the date is
    if columns.date.is_none() {
        columns.date = table
            .rows
            .first()
            .and_then(|row| row.iter().position(|c| parse_date(c).is_some()));
    }
    columns
}

pub fn operations(table: &Table, columns: &Columns) -> Vec<Operation> {
    let mut seen: HashMap<(Date, String, String), usize> = HashMap::new();
    table
        .rows
        .iter()
        .filter_map(|row| {
            let cell = |column: Option<usize>| column.and_then(|i| row.get(i));
            let value = |column| cell(column).and_then(|text| parse_amount(text));
            let date = parse_date(cell(columns.date)?)?;
            let size = |m: Money| m.to_f64().abs();
            let amount = value(columns.amount).or_else(|| {
                let debit = value(columns.debit).filter(|m| !m.is_zero());
                let credit = value(columns.credit).filter(|m| !m.is_zero());
                debit
                    .map(|m| Money::from(-size(m)))
                    .or_else(|| credit.map(|m| Money::from(size(m))))
            })?;
            let label = label_of(cell(columns.label).map_or("", String::as_str));
            // Two identical operations of one day are two operations
            let count = seen
                .entry((date, format!("{:.2}", amount.to_f64()), label.clone()))
                .or_default();
            *count += 1;
            let (id, former_id) = scoped(
                &table.account,
                &[
                    &date.to_string(),
                    &format!("{:.2}", amount.to_f64()),
                    &label,
                    &count.to_string(),
                ],
            );
            Some(Operation {
                date,
                label,
                amount,
                id,
                former_id,
            })
        })
        .filter(|op| !op.amount.is_zero())
        .collect()
}

fn alike(line: &str, label: &str) -> bool {
    let (line, label) = (line.to_lowercase(), label.to_lowercase());
    if line.is_empty() || label.is_empty() {
        return false;
    }
    let words: Vec<&str> = label
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 4)
        .collect();
    label.contains(&line)
        || line.contains(&label)
        || line
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| words.contains(&w))
}

fn known(data: &AppData, op: &Operation, paid: Money) -> bool {
    let date = op.date.to_string();
    data.months.values().any(|month| {
        let out = month.fixed.iter().chain(&month.variables);
        let lines: Vec<&Line> = if op.amount > Money::ZERO {
            month.income.iter().collect()
        } else {
            out.collect()
        };
        let imported = month
            .income
            .iter()
            .chain(&month.fixed)
            .chain(&month.variables)
            .flat_map(|l| &l.payments)
            .any(|p| p.bank_id == op.id || (!op.former_id.is_empty() && p.bank_id == op.former_id));
        // Typed by hand before the statement came
        imported
            || lines.iter().any(|l| {
                alike(&l.name, &op.label)
                    && l.payments
                        .iter()
                        .any(|p| p.bank_id.is_empty() && p.date == date && p.amount == paid)
            })
    })
}

fn file(data: &mut AppData, op: &Operation, month_start: u8, year: i16) -> Outcome {
    let paid = Money::from(op.amount.to_f64().abs());
    if known(data, op, paid) {
        return Outcome::Duplicate;
    }
    let key = month_of(op.date, month_start);
    if year_of(op.date, month_start) != year {
        return Outcome::OtherYear;
    }
    let Some(month) = data.months.get_mut(key) else {
        return Outcome::OtherYear;
    };
    let payment = Payment {
        date: op.date.to_string(),
        amount: paid,
        quick: false,
        bank_id: op.id.clone(),
    };
    let income = op.amount > Money::ZERO;
    let sections: &[Section] = if income {
        &[Section::Income]
    } else {
        &[Section::Fixed, Section::Variables]
    };
    for &section in sections {
        let planned = month.section_mut(section).iter_mut().find(|l| {
            l.payments.is_empty() && l.budget_total() == paid && alike(&l.name, &op.label)
        });
        if let Some(line) = planned {
            line.payments.push(payment);
            return Outcome::Pays {
                month: key,
                line: line.name.clone(),
            };
        }
    }
    let section = if income {
        Section::Income
    } else {
        Section::Variables
    };
    let lines = month.section_mut(section);
    let name = if op.label.is_empty() {
        op.date.to_string()
    } else {
        op.label.clone()
    };
    lines.push(Line {
        bank: paid,
        payments: vec![payment],
        ..Line::new(name)
    });
    lines.sort_by_key(|l| l.name.to_lowercase());
    Outcome::Adds {
        month: key,
        section,
    }
}

/// File the chosen operations, or all of them without a choice. One outcome each.
pub fn apply(
    data: &mut AppData,
    operations: &[Operation],
    chosen: Option<&[bool]>,
    month_start: u8,
    year: i16,
) -> Vec<Outcome> {
    operations
        .iter()
        .enumerate()
        .map(|(i, op)| {
            if chosen.is_some_and(|c| !c.get(i).copied().unwrap_or(false)) {
                Outcome::Duplicate
            } else {
                file(data, op, month_start, year)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amounts_and_dates_are_read_as_banks_write_them() {
        for (text, value) in [
            ("1'234.50", 1234.5),
            ("1.234,50", 1234.5),
            ("1,234.50", 1234.5),
            ("-12,00 CHF", -12.0),
            ("12.00-", -12.0),
            ("1,234", 1234.0),
        ] {
            assert_eq!(parse_amount(text), Some(Money::from(value)), "{text}");
        }
        for text in ["2026-03-05", "05.03.2026", "5/3/26"] {
            assert_eq!(
                parse_date(text).map(|d| d.to_string()),
                Some("2026-03-05".into())
            );
        }
    }

    #[test]
    fn a_csv_with_a_preamble_and_two_amount_columns() {
        let text = "Account;123\n\nDate;Libellé;Débit;Crédit;Solde\n\
                    05.03.2026;\"Migros; Lausanne\";42,50;;100\n25.03.2026;Salaire;;5000,00;5100\n";
        let Some(Statement::Table(table)) = read("a.csv", text.as_bytes()) else {
            panic!("no table");
        };
        let ops = operations(&table, &guess(&table));
        let seen: Vec<_> = ops.iter().map(|o| (o.label.as_str(), o.amount)).collect();
        assert_eq!(
            seen,
            [
                ("Migros; Lausanne", Money::from(-42.5)),
                ("Salaire", Money::from(5000.0))
            ]
        );
    }

    #[test]
    fn an_ofx_needs_no_columns() {
        let text = "OFXHEADER:100\n<OFX><ACCTID>9\n<STMTTRN><DTPOSTED>20260305120000\n\
                    <TRNAMT>-19.90\n<FITID>a1\n<NAME>Netflix\n</STMTTRN></OFX>";
        let Some(Statement::Operations(ops)) = read("a.ofx", text.as_bytes()) else {
            panic!("no operation");
        };
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].amount, Money::from(-19.9));
    }

    #[test]
    fn a_planned_line_is_paid_and_nothing_is_imported_twice() {
        let mut data = AppData::new_empty();
        let month = data.months.entry("MAR".into()).or_default();
        month.fixed.push(Line {
            bank: 19.9.into(),
            ..Line::new("Netflix")
        });
        let op = |label: &str, amount: f64, id: &str| Operation {
            date: jiff::civil::date(2026, 3, 5),
            label: label.into(),
            amount: amount.into(),
            id: id.into(),
            former_id: String::new(),
        };
        let ops = [op("NETFLIX.COM", -19.9, "1"), op("Migros", -42.0, "2")];
        let first = apply(&mut data, &ops, None, 1, 2026);
        assert_eq!(
            first,
            [
                Outcome::Pays {
                    month: "MAR",
                    line: "Netflix".into()
                },
                Outcome::Adds {
                    month: "MAR",
                    section: Section::Variables
                }
            ]
        );
        assert_eq!(
            apply(&mut data, &ops, None, 1, 2026),
            [Outcome::Duplicate, Outcome::Duplicate]
        );
        assert_eq!(
            apply(&mut data, &[op("x", -1.0, "3")], None, 1, 2027),
            [Outcome::OtherYear]
        );
    }

    #[test]
    fn the_same_payment_on_two_accounts_is_not_a_duplicate() {
        let file = |account: &str| {
            let text =
                format!("Compte;{account}\nDate;Libellé;Montant\n05.03.2026;Netflix;-19.90\n");
            match read("a.csv", text.as_bytes()) {
                Some(Statement::Table(table)) => operations(&table, &guess(&table)),
                _ => Vec::new(),
            }
        };
        let first = file("CH93 0076 2011 6238 5295 7");
        let second = file("DE89370400440532013000");
        let bare = file("-");
        assert_ne!(first[0].id, second[0].id);
        assert_eq!(first[0].former_id, bare[0].id);
        assert!(bare[0].former_id.is_empty());

        let mut data = AppData::new_empty();
        apply(&mut data, &bare, None, 1, 2026);
        assert_eq!(
            apply(&mut data, &first, None, 1, 2026),
            [Outcome::Duplicate]
        );
        let mut data = AppData::new_empty();
        apply(&mut data, &first, None, 1, 2026);
        assert_ne!(
            apply(&mut data, &second, None, 1, 2026),
            [Outcome::Duplicate]
        );
    }
}
