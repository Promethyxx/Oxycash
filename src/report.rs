use std::collections::BTreeMap;

use rust_xlsxwriter::{Format, Workbook, XlsxError};

use crate::compute::{INVOICE_OVERDUE, INVOICE_PAID, INVOICE_PARTIAL, compute_summary};
use crate::compute::{debt_stats, invoice_state};
use crate::i18n::tr;
use crate::model::{AppData, Line, MONTHS, parse_due};
use crate::money::Money;

const MONTH_KEYS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "mai", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

const SECTIONS: [(&str, &str); 4] = [
    ("sec_income", "income"),
    ("sec_withdrawals", "withdrawals"),
    ("sec_fixed", "fixed"),
    ("sec_variable", "variables"),
];

fn names(data: &AppData) -> BTreeMap<&str, &str> {
    data.categories
        .iter()
        .map(|c| (c.id.as_str(), c.name.as_str()))
        .collect()
}

fn amount(line: &Line) -> Money {
    let (bank, cash) = line.budget();
    bank + cash
}

fn category_name(names: &BTreeMap<&str, &str>, id: &str) -> String {
    names
        .get(id)
        .map_or_else(|| id.to_string(), |n| n.to_string())
}

/// Quoted when needed, and never read as a formula by a spreadsheet
fn csv_text(text: &str) -> String {
    let text = if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_string()
    };
    if text.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

/// One row per line of the year, semicolon separated, with a BOM so that Excel reads UTF-8
pub fn csv(data: &AppData, lang: &str) -> String {
    let names = names(data);
    let header = [
        "tut_2_title",
        "reg_section",
        "deb_name",
        "det_category",
        "col_bank",
        "col_cash",
        "deb_paid",
        "det_due",
        "det_doc",
    ]
    .map(|key| csv_text(&tr(lang, key)));
    let mut out = format!("\u{feff}{}\r\n", header.join(";"));
    for (month_key, label_key) in MONTHS.iter().zip(MONTH_KEYS) {
        let Some(month) = data.months.get(*month_key) else {
            continue;
        };
        let label = tr(lang, label_key);
        for (title, section) in SECTIONS {
            let title = tr(lang, title);
            for line in month.section(section) {
                let (bank, cash) = line.budget();
                let row = [
                    csv_text(&label),
                    csv_text(&title),
                    csv_text(&line.name),
                    csv_text(&category_name(&names, &line.category)),
                    format!("{:.2}", bank.to_f64()),
                    format!("{:.2}", cash.to_f64()),
                    format!("{:.2}", line.paid().to_f64()),
                    csv_text(&line.due),
                    csv_text(&line.doc_number),
                ];
                out.push_str(&row.join(";"));
                out.push_str("\r\n");
            }
        }
    }
    out
}

fn month_sheets(book: &mut Workbook, data: &AppData, lang: &str) -> Result<(), XlsxError> {
    let head = Format::new().set_bold();
    let money = Format::new().set_num_format("#,##0.00");
    let total_money = Format::new().set_bold().set_num_format("#,##0.00");
    let names = names(data);
    let columns = [
        "deb_name",
        "det_category",
        "col_bank",
        "col_cash",
        "col_total",
        "deb_paid",
        "det_due",
        "det_doc",
    ]
    .map(|key| tr(lang, key));
    for (month_key, label_key) in MONTHS.iter().zip(MONTH_KEYS) {
        let sheet = book.add_worksheet().set_name(tr(lang, label_key))?;
        let month = data.months.get(*month_key);
        let mut r = 0u32;
        for (title, section) in SECTIONS {
            sheet.write_with_format(r, 0, tr(lang, title), &head)?;
            r += 1;
            for (c, label) in columns.iter().enumerate() {
                sheet.write_with_format(r, c as u16, label, &head)?;
            }
            r += 1;
            let mut sums = [Money::ZERO; 4];
            for line in month.map(|m| m.section(section)).into_iter().flatten() {
                let (bank, cash) = line.budget();
                let values = [bank, cash, bank + cash, line.paid()];
                sheet.write(r, 0, &line.name)?;
                sheet.write(r, 1, category_name(&names, &line.category))?;
                for (i, (sum, value)) in sums.iter_mut().zip(values).enumerate() {
                    *sum += value;
                    sheet.write_with_format(r, i as u16 + 2, value.to_f64(), &money)?;
                }
                sheet.write(r, 6, &line.due)?;
                sheet.write(r, 7, &line.doc_number)?;
                r += 1;
            }
            sheet.write_with_format(r, 0, tr(lang, "col_total"), &head)?;
            for (i, sum) in sums.iter().enumerate() {
                sheet.write_with_format(r, i as u16 + 2, sum.to_f64(), &total_money)?;
            }
            r += 2;
        }
        sheet.set_column_width(0, 28)?;
        sheet.set_column_width(1, 20)?;
        for c in 2..8 {
            sheet.set_column_width(c, 14)?;
        }
    }
    Ok(())
}

fn by_category(
    data: &AppData,
    lang: &str,
    pick: impl Fn(&crate::model::Month) -> Vec<&Line>,
) -> BTreeMap<String, [Money; 12]> {
    let names = names(data);
    let mut rows: BTreeMap<String, [Money; 12]> = BTreeMap::new();
    for (i, key) in MONTHS.iter().enumerate() {
        let Some(month) = data.months.get(*key) else {
            continue;
        };
        for line in pick(month) {
            let name = match line.category.as_str() {
                "" => tr(lang, "det_none"),
                id => category_name(&names, id),
            };
            rows.entry(name).or_insert([Money::ZERO; 12])[i] += amount(line);
        }
    }
    rows
}

pub fn build(data: &AppData, lang: &str, year: i16) -> Result<Vec<u8>, XlsxError> {
    let mut book = Workbook::new();
    let head = Format::new().set_bold();
    let money = Format::new().set_num_format("#,##0.00");
    let total_money = Format::new().set_bold().set_num_format("#,##0.00");
    let months: Vec<String> = MONTH_KEYS.iter().map(|k| tr(lang, k)).collect();
    let total = tr(lang, "col_total");

    let sheet = book.add_worksheet().set_name(year.to_string())?;
    sheet.write_with_format(0, 0, tr(lang, "tab_charts"), &head)?;
    for (i, month) in months.iter().enumerate() {
        sheet.write_with_format(0, i as u16 + 1, month, &head)?;
    }
    sheet.write_with_format(0, 13, &total, &head)?;
    let rows = [
        (tr(lang, "charts_income"), 0),
        (tr(lang, "tab_expenses"), 1),
        (tr(lang, "charts_balance"), 2),
    ];
    for (row, (label, kind)) in rows.iter().enumerate() {
        let r = row as u32 + 1;
        sheet.write_with_format(r, 0, label, &head)?;
        let mut sum = 0.0;
        for (i, key) in MONTHS.iter().enumerate() {
            let value = data.months.get(*key).map_or(0.0, |m| {
                let s = compute_summary(m);
                match kind {
                    0 => s.income.to_f64(),
                    1 => s.expenses.to_f64(),
                    _ => (s.income - s.expenses).to_f64(),
                }
            });
            sum += value;
            sheet.write_with_format(r, i as u16 + 1, value, &money)?;
        }
        sheet.write_with_format(r, 13, sum, &total_money)?;
    }
    sheet.set_column_width(0, 24)?;

    let sheet = book.add_worksheet().set_name(tr(lang, "tab_categories"))?;
    let mut r = 0u32;
    let sections: [(String, BTreeMap<String, [Money; 12]>, bool); 2] = [
        (
            tr(lang, "charts_income"),
            by_category(data, lang, |m| m.income.iter().collect()),
            false,
        ),
        (
            tr(lang, "tab_expenses"),
            by_category(data, lang, |m| m.fixed.iter().chain(&m.variables).collect()),
            true,
        ),
    ];
    for (title, rows, with_budget) in &sections {
        sheet.write_with_format(r, 0, title, &head)?;
        for (i, month) in months.iter().enumerate() {
            sheet.write_with_format(r, i as u16 + 1, month, &head)?;
        }
        sheet.write_with_format(r, 13, &total, &head)?;
        if *with_budget {
            sheet.write_with_format(r, 14, tr(lang, "mode_budget"), &head)?;
            sheet.write_with_format(r, 15, tr(lang, "deb_left"), &head)?;
        }
        r += 1;
        for (name, values) in rows {
            sheet.write(r, 0, name)?;
            let mut sum = Money::ZERO;
            for (i, value) in values.iter().enumerate() {
                sum += *value;
                sheet.write_with_format(r, i as u16 + 1, value.to_f64(), &money)?;
            }
            sheet.write_with_format(r, 13, sum.to_f64(), &total_money)?;
            let budget = data
                .categories
                .iter()
                .find(|c| c.name == *name)
                .map_or(Money::ZERO, |c| c.budget);
            if *with_budget && budget > Money::ZERO {
                sheet.write_with_format(r, 14, budget.to_f64(), &money)?;
                sheet.write_with_format(r, 15, (budget - sum).to_f64(), &money)?;
            }
            r += 1;
        }
        r += 1;
    }
    sheet.set_column_width(0, 24)?;

    if !data.vat_rates.is_empty() {
        let mut quarters = [[Money::ZERO; 2]; 4];
        for (i, key) in MONTHS.iter().enumerate() {
            let Some(month) = data.months.get(*key) else {
                continue;
            };
            let vat = |lines: &[Line]| -> Money {
                lines
                    .iter()
                    .filter_map(|l| Some(amount(l).vat_in(data.line_vat_bp(l)?)))
                    .sum()
            };
            quarters[i / 3][0] += vat(&month.income);
            quarters[i / 3][1] += vat(&month.fixed) + vat(&month.variables);
        }
        let sheet = book.add_worksheet().set_name(tr(lang, "vat"))?;
        sheet.write_with_format(0, 1, tr(lang, "charts_income"), &head)?;
        sheet.write_with_format(0, 2, tr(lang, "tab_expenses"), &head)?;
        sheet.write_with_format(0, 3, tr(lang, "charts_balance"), &head)?;
        for (q, [collected, deductible]) in quarters.iter().enumerate() {
            let r = q as u32 + 1;
            sheet.write_with_format(r, 0, format!("Q{}", q + 1), &head)?;
            sheet.write_with_format(r, 1, collected.to_f64(), &money)?;
            sheet.write_with_format(r, 2, deductible.to_f64(), &money)?;
            sheet.write_with_format(r, 3, (*collected - *deductible).to_f64(), &money)?;
        }
        let (collected, deductible) = quarters
            .iter()
            .fold((Money::ZERO, Money::ZERO), |(c, d), q| (c + q[0], d + q[1]));
        sheet.write_with_format(5, 0, &total, &head)?;
        sheet.write_with_format(5, 1, collected.to_f64(), &total_money)?;
        sheet.write_with_format(5, 2, deductible.to_f64(), &total_money)?;
        sheet.write_with_format(5, 3, (collected - deductible).to_f64(), &total_money)?;
        sheet.set_column_width(0, 14)?;
    }

    let invoices: Vec<_> = data.debts.iter().filter(|d| d.receivable).collect();
    if !invoices.is_empty() {
        let today = jiff::ZonedDateTime::now().date();
        let sheet = book.add_worksheet().set_name(tr(lang, "tab_invoices"))?;
        let columns = [
            tr(lang, "tab_invoices"),
            tr(lang, "deb_name"),
            tr(lang, "inv_due"),
            total.clone(),
            tr(lang, "deb_paid"),
            tr(lang, "deb_left"),
            String::new(),
        ];
        for (c, label) in columns.iter().enumerate() {
            sheet.write_with_format(0, c as u16, label, &head)?;
        }
        for (i, debt) in invoices.iter().enumerate() {
            let r = i as u32 + 1;
            let stats = debt_stats(data, &debt.id);
            let left = (debt.balance - stats.paid).max(Money::ZERO);
            let due = parse_due(&debt.date).and_then(|text| text.parse().ok());
            let state = invoice_state(
                stats.paid > Money::ZERO && left <= Money::ZERO,
                stats.paid,
                left,
                due,
                today,
            );
            let status = match state {
                INVOICE_PAID => tr(lang, "inv_paid"),
                INVOICE_OVERDUE => tr(lang, "inv_overdue"),
                INVOICE_PARTIAL => tr(lang, "inv_partial"),
                _ => String::new(),
            };
            sheet.write(r, 0, &debt.creditor)?;
            sheet.write(r, 1, &debt.rep)?;
            sheet.write(r, 2, &debt.date)?;
            sheet.write_with_format(r, 3, debt.balance.to_f64(), &money)?;
            sheet.write_with_format(r, 4, stats.paid.to_f64(), &money)?;
            sheet.write_with_format(r, 5, left.to_f64(), &money)?;
            sheet.write(r, 6, status)?;
        }
        sheet.set_column_width(0, 24)?;
        sheet.set_column_width(1, 24)?;
    }

    month_sheets(&mut book, data, lang)?;

    book.save_to_buffer()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_line() -> AppData {
        let mut data = AppData::new_empty();
        let month = data.months.entry("FEB".into()).or_default();
        month.fixed.push(Line {
            name: "=Rent; \"flat\"".into(),
            bank: 1000.0.into(),
            ..Default::default()
        });
        data
    }

    #[test]
    fn a_csv_row_is_escaped_and_carries_its_month() {
        let text = csv(&one_line(), "en");
        assert!(text.starts_with('\u{feff}'));
        assert_eq!(text.lines().count(), 2);
        assert!(text.contains("February;Fixed;\"'=Rent; \"\"flat\"\"\";;1000.00;0.00;0.00;;"));
    }

    #[test]
    fn the_report_builds_in_every_language() {
        for (lang, _) in crate::i18n::languages() {
            assert!(build(&one_line(), &lang, 2026).is_ok(), "{lang}");
        }
    }

    #[test]
    fn a_report_is_a_zip_with_one_sheet_per_part() {
        let mut data = AppData::new_empty();
        data.debts.push(crate::model::Debt {
            id: "d1".into(),
            receivable: true,
            balance: 100.0.into(),
            ..Default::default()
        });
        let bytes = build(&data, "en", 2026).unwrap_or_default();
        assert_eq!(&bytes[..2], b"PK");
        assert!(bytes.len() > 1000);
        let without = build(&AppData::new_empty(), "en", 2026).unwrap_or_default();
        assert!(!without.is_empty());
        data.add_vat_rate("normal", 810);
        let with_vat = build(&data, "en", 2026).unwrap_or_default();
        assert!(with_vat.len() > bytes.len());
    }
}
