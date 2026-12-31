use super::*;
use crate::model::{Debt, ExpenseEntry};

fn sample() -> AppData {
    let mut data = AppData::new_empty();
    data.prepare_categories(|key| key.to_string());
    data.add_vat_rate("normal", 810);
    let month = data.months.entry("FEB".into()).or_default();
    let mut rent = Line::new("Rent");
    rent.bank = 1000.0.into();
    rent.recurring = Some(crate::model::Recurring {
        freq: 1,
        start: "FEB".into(),
    });
    rent.payments.push(Payment {
        date: "2026-02-01".into(),
        amount: 400.0.into(),
        quick: true,
        bank_id: "b1".into(),
    });
    month.fixed.push(rent);
    month.variables.push(Line::new("Food"));
    data.debts.push(Debt {
        creditor: "Bank".into(),
        balance: 500.0.into(),
        notes: vec![DebtNote {
            label: "Ref".into(),
            value: "42".into(),
        }],
        ..Default::default()
    });
    data.debts.push(Debt {
        creditor: "Client".into(),
        receivable: true,
        balance: 80.0.into(),
        ..Default::default()
    });
    data.savings.savings.push(SavingsProject {
        label: "Trip".into(),
        rows: vec![SavingsRow {
            name: "Train".into(),
            target: 90.0.into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    data.savings.wishlists.push(Wishlist {
        id: String::new(),
        label: "Home".into(),
        items: vec![],
    });
    data.expenses.fixed.push(ExpenseEntry {
        name: "Water".into(),
        monthly: [10.0.into(); 12],
    });
    data.rebates.push(Rebate {
        name: "Rent".into(),
        section: crate::model::Section::Fixed,
        value: 5.0,
        percent: true,
        freq: 3,
        start: "MAR".into(),
        ..Default::default()
    });
    data.projection.generate();
    data.assign_ids();
    data
}

fn export(data: &AppData, lang: &str) -> Workbook {
    let bytes = crate::accounting::report::build(data, lang, 2026).unwrap_or_default();
    match read(&bytes) {
        Ok(book) => book,
        Err(e) => panic!("{lang}: {e:?}"),
    }
}

fn edit(book: &mut Workbook, kind: Kind, f: impl FnOnce(&mut Vec<Vec<Cell>>)) {
    if let Some(table) = book.tables.iter_mut().find(|t| t.sheet.kind == kind) {
        f(&mut table.rows);
    }
}

fn applied(book: &Workbook) -> AppData {
    match apply(book) {
        Ok(data) => data,
        Err(e) => panic!("{e:?}"),
    }
}

fn feb(data: &AppData) -> &crate::model::Month {
    &data.months["FEB"]
}

#[test]
fn an_untouched_export_gives_back_the_same_data() {
    let data = sample();
    for (lang, _) in crate::i18n::languages() {
        let book = export(&data, lang);
        let next = applied(&book);
        assert_eq!(
            serde_json::to_value(&next).ok(),
            serde_json::to_value(&data).ok(),
            "{lang}"
        );
        assert!(changes(&data, &next, &book).is_empty(), "{lang}");
    }
}

#[test]
fn edited_added_and_removed_rows_are_taken() {
    let data = sample();
    let mut book = export(&data, "fr");
    edit(&mut book, Kind::Month(1), |rows| {
        rows[0][3] = Cell::Number(1100.0);
        rows.remove(1);
        let mut new = rows[0].clone();
        new[1] = "Phone".into();
        new[7] = "".into();
        rows.push(new);
    });
    edit(&mut book, Kind::Payments, |rows| {
        let mut new = rows[0].clone();
        new[1] = "Phone".into();
        new[2] = "05.02.2026".into();
        new[4] = "".into();
        new[5] = "".into();
        rows.push(new);
    });
    let next = applied(&book);
    let fixed = &feb(&next).fixed;
    assert_eq!(fixed[0].bank, Money::from(1100.0));
    assert!(fixed[0].recurring.is_some());
    assert_eq!(fixed[0].payments[0].bank_id, "b1");
    assert!(fixed[0].payments[0].quick);
    assert_eq!(fixed[1].name, "Phone");
    assert_eq!(fixed[1].payments[0].date, "2026-02-05");
    assert_ne!(fixed[0].id, fixed[1].id);
    assert!(feb(&next).variables.is_empty());
    let changes = changes(&data, &next, &book);
    let month = &changes[0];
    assert_eq!((month.added, month.changed, month.removed), (1, 1, 1));
}

#[test]
fn a_deleted_debt_takes_its_notes_with_it() {
    let data = sample();
    let mut book = export(&data, "en");
    edit(&mut book, Kind::Debts, Vec::clear);
    let next = applied(&book);
    assert_eq!(next.debts.len(), 1);
    assert_eq!(next.debts[0].creditor, "Client");
}

#[test]
fn a_cell_that_cannot_be_read_is_named() {
    let mut book = export(&sample(), "en");
    edit(&mut book, Kind::Month(1), |rows| rows[0][3] = "abc".into());
    assert_eq!(
        apply(&book).map(|_| ()),
        Err(Error::Cell {
            sheet: "February".into(),
            row: 2
        })
    );
}

#[test]
fn another_file_is_refused() {
    assert!(read(b"not a workbook").is_err());
}

#[test]
fn more_hidden_columns_than_headers_is_refused() {
    let mut sheet = Sheet {
        kind: Kind::VatRates,
        title: "Debts".into(),
        headers: vec!["Name".into()],
        hidden: 1,
    };
    assert!(headers_match(&sheet, &[]));
    sheet.hidden = 2;
    assert!(!headers_match(&sheet, &["Name".to_string()]));
}
