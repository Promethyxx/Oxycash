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
                id => names
                    .get(id)
                    .map_or_else(|| id.to_string(), |n| n.to_string()),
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

    book.save_to_buffer()
}

#[cfg(test)]
mod tests {
    use super::*;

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
