// Reads back the XLSX export. A cell left as it was keeps the value it stands for, so what
// the sheets do not show is not lost.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Cursor;

use calamine::{Data, Reader, Xlsx};

use crate::model::{
    AppData, Category, Debt, DebtNote, ExpenseEntry, Line, MONTHS, Payment, ProjectionBracket,
    ProjectionColumn, Rebate, SavingsPoll, SavingsProject, SavingsRow, VatRate, Wishlist,
    WishlistItem, parse_due, parse_percent,
};
use crate::money::{Money, parse_number};
use crate::workbook::{Cell, Kind, META, Meta, SECTIONS, Table, VERSION, tables};

pub struct Workbook {
    pub meta: Meta,
    pub base: AppData,
    pub tables: Vec<Table>,
}

#[derive(Debug, PartialEq)]
pub enum Error {
    /// Not a file written by the export, or a sheet or a column of it is gone
    Unreadable,
    /// A cell that cannot be understood, with its row as the spreadsheet numbers it
    Cell { sheet: String, row: usize },
}

#[derive(Debug, Default, PartialEq)]
pub struct Change {
    pub sheet: String,
    pub added: usize,
    pub changed: usize,
    pub removed: usize,
}

fn cell(data: &Data) -> Cell {
    match data {
        Data::Int(value) => Cell::Number(*value as f64),
        Data::Float(value) => Cell::Number(*value),
        Data::Bool(on) => Cell::from(if *on { "x" } else { "" }),
        Data::String(text) => Cell::from(text.as_str()),
        // A date typed in the spreadsheet
        Data::DateTime(time) => {
            let (year, month, day, ..) = time.to_ymd_hms_milli();
            Cell::from(format!("{year:04}-{month:02}-{day:02}"))
        }
        Data::DateTimeIso(text) => Cell::from(text.get(..10).unwrap_or(text)),
        _ => Cell::from(""),
    }
}

pub fn read(bytes: &[u8]) -> Result<Workbook, Error> {
    let bad = |_| Error::Unreadable;
    let mut book: Xlsx<_> = Xlsx::new(Cursor::new(bytes)).map_err(bad)?;
    let range = book.worksheet_range(META).map_err(bad)?;
    let column = |c: usize| -> String {
        range
            .rows()
            .filter_map(|row| row.get(c))
            .map(|data| match data {
                Data::String(text) => text.as_str(),
                _ => "",
            })
            .collect()
    };
    let meta: Meta = serde_json::from_str(&column(0)).map_err(|_| Error::Unreadable)?;
    if meta.version != VERSION {
        return Err(Error::Unreadable);
    }
    let base = AppData::from_json(&column(1)).map_err(|_| Error::Unreadable)?;
    let mut tables = Vec::new();
    for sheet in &meta.sheets {
        let range = book.worksheet_range(&sheet.title).map_err(bad)?;
        // A range starts at the first cell in use, which may not be the first of the sheet
        let (first_row, first_column) = range.start().unwrap_or_default();
        if first_row != 0 || first_column != 0 {
            return Err(Error::Unreadable);
        }
        let mut rows = range
            .rows()
            .map(|row| row.iter().map(cell).collect::<Vec<_>>());
        let headers: Vec<String> = rows.next().unwrap_or_default().iter().map(text).collect();
        let width = sheet.headers.len();
        if headers.len() < width - sheet.hidden
            || sheet.headers[..width - sheet.hidden]
                .iter()
                .zip(&headers)
                .any(|(wanted, found)| wanted.trim() != found)
        {
            return Err(Error::Unreadable);
        }
        let rows = rows
            .map(|mut row| {
                row.resize(width, Cell::from(""));
                row
            })
            .collect();
        tables.push(Table {
            sheet: sheet.clone(),
            rows,
        });
    }
    Ok(Workbook { meta, base, tables })
}

fn text(cell: &Cell) -> String {
    match cell {
        Cell::Text(text) => text.trim().to_string(),
        Cell::Number(value) => value.to_string(),
    }
}

fn blank(row: &[Cell]) -> bool {
    row.iter().all(|c| text(c).is_empty())
}

/// One row of a sheet, next to the row the entry it stands for was written as
struct Row<'a> {
    sheet: &'a str,
    number: usize,
    cells: &'a [Cell],
    before: Option<&'a [Cell]>,
}

impl Row<'_> {
    fn bad(&self) -> Error {
        Error::Cell {
            sheet: self.sheet.to_string(),
            row: self.number,
        }
    }

    fn text(&self, c: usize) -> String {
        self.cells.get(c).map(text).unwrap_or_default()
    }

    fn changed(&self, c: usize) -> bool {
        self.before
            .is_none_or(|before| before.get(c).map(text).unwrap_or_default() != self.text(c))
    }

    fn number(&self, c: usize) -> Result<f64, Error> {
        match self.cells.get(c) {
            Some(Cell::Number(value)) => Ok(*value),
            _ if self.text(c).is_empty() => Ok(0.0),
            _ => parse_number(&self.text(c)).ok_or_else(|| self.bad()),
        }
    }

    fn money(&self, c: usize) -> Result<Money, Error> {
        self.number(c).map(Money::from)
    }

    fn date(&self, c: usize) -> Result<String, Error> {
        parse_due(&self.text(c)).ok_or_else(|| self.bad())
    }

    fn flag(&self, c: usize) -> bool {
        !matches!(self.text(c).as_str(), "" | "0")
    }

    fn position(&self, c: usize, words: &[String]) -> Result<usize, Error> {
        let wanted = self.text(c).to_lowercase();
        words
            .iter()
            .position(|word| word.to_lowercase() == wanted)
            .ok_or_else(|| self.bad())
    }

    /// Set a field from a cell, only when the cell was edited
    fn set<T>(
        &self,
        c: usize,
        field: &mut T,
        value: impl Fn(&Self, usize) -> Result<T, Error>,
    ) -> Result<(), Error> {
        if self.changed(c) {
            *field = value(self, c)?;
        }
        Ok(())
    }

    fn set_text(&self, c: usize, field: &mut String) {
        if self.changed(c) {
            *field = self.text(c);
        }
    }
}

/// The rows of a sheet, the ones written from the data standing next to the ones read
struct Pair<'a> {
    read: &'a Table,
    written: &'a Table,
}

impl<'a> Pair<'a> {
    /// `keys` are the columns that tell which entry a row stands for
    fn rows(&self, keys: &'a [usize]) -> impl Iterator<Item = Row<'a>> {
        let key = move |row: &[Cell]| -> Vec<String> {
            keys.iter()
                .map(|&c| row.get(c).map(text).unwrap_or_default())
                .collect()
        };
        let before: HashMap<Vec<String>, &'a [Cell]> = self
            .written
            .rows
            .iter()
            .map(|row| (key(row), row.as_slice()))
            .collect();
        let sheet = self.read.sheet.title.as_str();
        self.read
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| !blank(row))
            .map(move |(i, row)| Row {
                sheet,
                number: i + 2,
                cells: row,
                before: before.get(&key(row)).copied(),
            })
    }
}

/// The entry of a row, or a new one. A row copied in the spreadsheet counts as new.
fn take<'a, T: Clone>(
    found: Option<&'a T>,
    id: &str,
    used: &mut HashSet<String>,
    new: impl FnOnce() -> T,
) -> (T, bool) {
    match found {
        Some(entry) if !id.is_empty() && used.insert(id.to_string()) => (entry.clone(), false),
        _ => (new(), true),
    }
}

/// The data the workbook now describes
pub fn apply(book: &Workbook) -> Result<AppData, Error> {
    let words = &book.meta.words;
    let lang = "en";
    let written = tables(&book.base, words, lang);
    let sheet = |kind: Kind| -> Result<Pair<'_>, Error> {
        let read = book.tables.iter().find(|t| t.sheet.kind == kind);
        let written = written.iter().find(|t| t.sheet.kind == kind);
        read.zip(written)
            .map(|(read, written)| Pair { read, written })
            .ok_or(Error::Unreadable)
    };
    let base = &book.base;
    let mut data = base.clone();
    let mut used = HashSet::new();

    data.vat_rates.clear();
    for row in sheet(Kind::VatRates)?.rows(&[2]) {
        let id = row.text(2);
        let found = base.vat_rates.iter().find(|r| r.id == id);
        let (mut rate, new) = take(found, &id, &mut used, || VatRate {
            id: String::new(),
            name: String::new(),
            bp: 0,
        });
        row.set_text(0, &mut rate.name);
        row.set(1, &mut rate.bp, |row, c| {
            parse_percent(&row.text(c)).ok_or_else(|| row.bad())
        })?;
        if new {
            rate.id = format!("vat-{}", Category::new("").id);
        }
        data.vat_rates.push(rate);
    }

    data.categories.clear();
    for row in sheet(Kind::Categories)?.rows(&[3]) {
        let id = row.text(3);
        let found = base.categories.iter().find(|c| c.id == id);
        let (mut category, _) = take(found, &id, &mut used, || Category::new(row.text(0)));
        row.set_text(0, &mut category.name);
        row.set(1, &mut category.budget, Row::money)?;
        if row.changed(2) {
            category.vat = match row.text(2) {
                name if name.is_empty() => String::new(),
                name => data
                    .vat_rates
                    .iter()
                    .find(|r| r.name == name)
                    .map(|r| r.id.clone())
                    .ok_or_else(|| row.bad())?,
            };
        }
        data.categories.push(category);
    }
    for locked in base.categories.iter().filter(|c| c.locked()) {
        if data.categories.iter().all(|c| c.id != locked.id) {
            data.categories.push(locked.clone());
        }
    }

    debts(base, &mut data, &sheet, &mut used)?;
    months(base, &mut data, &sheet, words, &mut used)?;
    savings(base, &mut data, &sheet, &mut used)?;

    let expenses = sheet(Kind::Expenses)?;
    let mut lists: [Vec<ExpenseEntry>; 4] = Default::default();
    for row in expenses.rows(&[0, 1]) {
        let section = row.position(0, &words.sections)?;
        let mut monthly = [Money::ZERO; 12];
        for (i, value) in monthly.iter_mut().enumerate() {
            *value = row.money(i + 2)?;
        }
        lists[section].push(ExpenseEntry {
            name: row.text(1),
            monthly,
        });
    }
    let [income, withdrawals, fixed, variables] = lists;
    if !income.is_empty() {
        return Err(Error::Cell {
            sheet: expenses.read.sheet.title.clone(),
            row: 1,
        });
    }
    data.expenses.withdrawals = withdrawals;
    data.expenses.fixed = fixed;
    data.expenses.occasional = variables;

    projection(base, &mut data, &sheet(Kind::Projection)?)?;

    data.rebates.clear();
    for row in sheet(Kind::Rebates)?.rows(&[7]) {
        let id = row.text(7);
        let found = base.rebates.iter().find(|r| r.id == id);
        let (mut rule, new) = take(found, &id, &mut used, Rebate::default);
        row.set_text(0, &mut rule.name);
        if row.changed(1) {
            rule.section = SECTIONS[row.position(1, &words.sections)?].to_string();
        }
        rule.refund = row.flag(2);
        row.set(3, &mut rule.value, Row::number)?;
        rule.percent = row.flag(4);
        row.set(5, &mut rule.freq, |row, c| {
            let months = row.number(c)?;
            (1.0..=120.0)
                .contains(&months)
                .then_some(months as u32)
                .ok_or_else(|| row.bad())
        })?;
        if row.changed(6) {
            rule.start = MONTHS[row.position(6, &words.months)?].to_string();
        }
        if new {
            rule.id = String::new();
        }
        data.rebates.push(rule);
    }

    data.assign_ids();
    Ok(data)
}

type Sheets<'s, 'a> = &'s dyn Fn(Kind) -> Result<Pair<'a>, Error>;

fn debts(
    base: &AppData,
    data: &mut AppData,
    sheet: Sheets,
    used: &mut HashSet<String>,
) -> Result<(), Error> {
    let mut debts: Vec<(usize, Debt)> = Vec::new();
    for (kind, receivable) in [(Kind::Debts, false), (Kind::Invoices, true)] {
        for row in sheet(kind)?.rows(&[9]) {
            let id = row.text(9);
            // A row moved from one sheet to the other has no row to compare to
            let at = base.debts.iter().position(|d| d.id == id);
            let found = at.and_then(|i| base.debts.get(i));
            let (mut debt, new) = take(found, &id, used, Debt::default);
            debt.receivable = receivable;
            row.set_text(0, &mut debt.creditor);
            row.set_text(1, &mut debt.rep);
            row.set(2, &mut debt.balance, Row::money)?;
            row.set(3, &mut debt.balance_ok, Row::money)?;
            row.set_text(4, &mut debt.status);
            row.set_text(5, &mut debt.pursuit);
            row.set_text(6, &mut debt.date);
            row.set(7, &mut debt.rate, Row::number)?;
            row.set(8, &mut debt.fee, Row::money)?;
            for (c, extra) in [(3, "balance-ok"), (4, "status"), (5, "pursuit")] {
                let typed = row.changed(c) && !matches!(row.text(c).as_str(), "" | "0");
                if typed && debt.extras.iter().all(|e| e != extra) {
                    debt.extras.push(extra.to_string());
                }
            }
            debt.notes.clear();
            if new {
                debt.id = format!("debt-{}", Category::new("").id);
            }
            debts.push((at.filter(|_| !new).unwrap_or(usize::MAX), debt));
        }
    }
    debts.sort_by_key(|(at, _)| *at);
    data.debts = debts.into_iter().map(|(_, debt)| debt).collect();

    let notes = sheet(Kind::Notes)?;
    for row in notes.rows(&[3, 1, 2]) {
        let (id, creditor) = (row.text(3), row.text(0));
        let by_id = data
            .debts
            .iter()
            .position(|d| d.id == id && !row.changed(0));
        let at = by_id.or_else(|| data.debts.iter().position(|d| d.creditor == creditor));
        match at.and_then(|i| data.debts.get_mut(i)) {
            Some(debt) => debt.notes.push(DebtNote {
                label: row.text(1),
                value: row.text(2),
            }),
            // Its debt was deleted
            None if base.debts.iter().any(|d| d.id == id) => {}
            None => return Err(row.bad()),
        }
    }
    Ok(())
}

fn months(
    base: &AppData,
    data: &mut AppData,
    sheet: Sheets,
    words: &crate::workbook::Words,
    used: &mut HashSet<String>,
) -> Result<(), Error> {
    let lines: HashMap<&str, &Line> = base
        .months
        .values()
        .flat_map(|m| SECTIONS.iter().flat_map(|s| m.section(s)))
        .map(|line| (line.id.as_str(), line))
        .collect();
    for (i, key) in MONTHS.iter().enumerate() {
        let mut month = base.months.get(*key).cloned().unwrap_or_default();
        for section in SECTIONS {
            month.section_mut(section).clear();
        }
        for row in sheet(Kind::Month(i))?.rows(&[7]) {
            let section = SECTIONS[row.position(0, &words.sections)?];
            let id = row.text(7);
            let (mut line, new) = take(lines.get(id.as_str()).copied(), &id, used, Line::default);
            row.set_text(1, &mut line.name);
            if row.changed(2) {
                line.category = match row.text(2) {
                    name if name.is_empty() => String::new(),
                    name => match data.categories.iter().find(|c| c.name == name) {
                        Some(category) => category.id.clone(),
                        None => {
                            let category = Category::new(name);
                            let id = category.id.clone();
                            data.categories.push(category);
                            id
                        }
                    },
                };
            }
            row.set(3, &mut line.bank, Row::money)?;
            row.set(4, &mut line.cash, Row::money)?;
            row.set(5, &mut line.due, Row::date)?;
            row.set_text(6, &mut line.doc_number);
            line.payments.clear();
            if new {
                line.id = format!("line-{}", Category::new("").id);
            }
            if line
                .debt_id
                .as_ref()
                .is_some_and(|d| data.debts.iter().all(|debt| &debt.id != d))
            {
                line.debt_id = None;
            }
            month.section_mut(section).push(line);
        }
        data.months.insert(key.to_string(), month);
    }

    for row in sheet(Kind::Payments)?.rows(&[4, 5]) {
        let month = row.position(0, &words.months)?;
        let (name, id) = (row.text(1), row.text(4));
        let amount = row.money(3)?;
        let date = row.date(2)?;
        if date.is_empty() {
            return Err(row.bad());
        }
        let original = lines
            .get(id.as_str())
            .and_then(|line| line.payments.get(row.number(5).ok()? as usize))
            .filter(|_| row.before.is_some());
        let payment = Payment {
            date,
            amount,
            quick: original.is_some_and(|p| p.quick),
            bank_id: original.map(|p| p.bank_id.clone()).unwrap_or_default(),
        };
        let moved = row.changed(0) || row.changed(1);
        let Some(target) = data.months.get_mut(MONTHS[month]) else {
            return Err(row.bad());
        };
        let found = SECTIONS
            .iter()
            .flat_map(|s| target.section(s).iter().enumerate().map(move |l| (*s, l)))
            .find(|(_, (_, line))| {
                if moved {
                    line.name == name
                } else {
                    line.id == id
                }
            })
            .map(|(section, (at, _))| (section, at));
        match found {
            Some((section, at)) => target.section_mut(section)[at].payments.push(payment),
            // Its line was deleted
            None if !moved && lines.contains_key(id.as_str()) => {}
            None => return Err(row.bad()),
        }
    }
    Ok(())
}

fn savings(
    base: &AppData,
    data: &mut AppData,
    sheet: Sheets,
    used: &mut HashSet<String>,
) -> Result<(), Error> {
    let old = &base.savings;
    let mut projects: Vec<SavingsProject> = Vec::new();
    // Projects first, so that their rows find them whatever the order
    let pair = sheet(Kind::Savings)?;
    let mut entries = Vec::new();
    for row in pair.rows(&[4, 5]) {
        if !row.text(1).is_empty() {
            entries.push(row);
            continue;
        }
        let id = row.text(4);
        let found = old.savings.iter().find(|p| p.id == id);
        let (mut project, new) = take(found, &id, used, SavingsProject::default);
        row.set_text(0, &mut project.label);
        row.set(2, &mut project.saved, Row::money)?;
        row.set(3, &mut project.target, Row::money)?;
        project.rows.clear();
        if new {
            project.id = format!("project-{}", Category::new("").id);
        }
        projects.push(project);
    }
    for row in entries {
        let (project_id, id, label) = (row.text(4), row.text(5), row.text(0));
        let by_id = projects
            .iter()
            .position(|p| p.id == project_id && !row.changed(0));
        let at = by_id.or_else(|| projects.iter().position(|p| p.label == label));
        if at.is_none() && !row.changed(0) && old.savings.iter().any(|p| p.id == project_id) {
            continue;
        }
        let at = at.unwrap_or_else(|| {
            projects.push(SavingsProject {
                id: format!("project-{}", Category::new("").id),
                label: label.clone(),
                ..Default::default()
            });
            projects.len() - 1
        });
        let found = old
            .savings
            .iter()
            .flat_map(|p| &p.rows)
            .find(|r| r.id == id);
        let (mut entry, new) = take(found, &id, used, SavingsRow::default);
        row.set_text(1, &mut entry.name);
        row.set(2, &mut entry.saved, Row::money)?;
        row.set(3, &mut entry.target, Row::money)?;
        if new {
            entry.id = String::new();
        }
        projects[at].rows.push(entry);
    }
    data.savings.savings = projects;

    data.savings.polls.clear();
    for row in sheet(Kind::Polls)?.rows(&[3]) {
        let id = row.text(3);
        let found = old.polls.iter().find(|p| p.id == id);
        let (mut poll, new) = take(found, &id, used, || SavingsPoll {
            id: String::new(),
            name: String::new(),
            total: Money::ZERO,
            goal: Money::ZERO,
        });
        row.set_text(0, &mut poll.name);
        row.set(1, &mut poll.total, Row::money)?;
        row.set(2, &mut poll.goal, Row::money)?;
        if new {
            poll.id = String::new();
        }
        data.savings.polls.push(poll);
    }

    let mut lists: Vec<Wishlist> = Vec::new();
    let pair = sheet(Kind::Wishlists)?;
    let mut items = Vec::new();
    for row in pair.rows(&[4, 5]) {
        if !row.text(1).is_empty() {
            items.push(row);
            continue;
        }
        let id = row.text(4);
        let found = old.wishlists.iter().find(|l| l.id == id);
        let (mut list, new) = take(found, &id, used, || Wishlist {
            id: String::new(),
            label: String::new(),
            items: Vec::new(),
        });
        row.set_text(0, &mut list.label);
        list.items.clear();
        if new {
            list.id = format!("list-{}", Category::new("").id);
        }
        lists.push(list);
    }
    for row in items {
        let (list_id, id, label) = (row.text(4), row.text(5), row.text(0));
        let by_id = lists
            .iter()
            .position(|l| l.id == list_id && !row.changed(0));
        let at = by_id.or_else(|| lists.iter().position(|l| l.label == label));
        if at.is_none() && !row.changed(0) && old.wishlists.iter().any(|l| l.id == list_id) {
            continue;
        }
        let at = at.unwrap_or_else(|| {
            lists.push(Wishlist {
                id: format!("list-{}", Category::new("").id),
                label: label.clone(),
                items: Vec::new(),
            });
            lists.len() - 1
        });
        let found = old
            .wishlists
            .iter()
            .flat_map(|l| &l.items)
            .find(|i| i.id == id);
        let (mut item, new) = take(found, &id, used, || WishlistItem {
            id: String::new(),
            name: String::new(),
            price: Money::ZERO,
            url: String::new(),
        });
        row.set_text(1, &mut item.name);
        row.set(2, &mut item.price, Row::money)?;
        row.set_text(3, &mut item.url);
        if new {
            item.id = String::new();
        }
        lists[at].items.push(item);
    }
    data.savings.wishlists = lists;
    Ok(())
}

fn projection(base: &AppData, data: &mut AppData, pair: &Pair) -> Result<(), Error> {
    // The last column holds where the column stood
    let width = pair.read.sheet.headers.len();
    let brackets = width.saturating_sub(6);
    let mut columns = Vec::new();
    let mut values: Vec<Vec<Money>> = vec![Vec::new(); brackets];
    for row in pair.rows(&[0]) {
        let old = row.before.and_then(|_| {
            base.projection
                .columns
                .iter()
                .find(|c| c.name == row.text(0))
        });
        let mut column = old.cloned().unwrap_or_else(|| ProjectionColumn {
            name: row.text(0),
            value: Money::ZERO,
            is_income: false,
            delta_type: "fixed".to_string(),
            delta_val: 0.0,
        });
        column.name = row.text(0);
        column.is_income = row.flag(1);
        column.delta_type = if row.flag(2) { "pct" } else { "fixed" }.to_string();
        column.delta_val = row.number(3)?;
        column.value = row.money(4)?;
        // The first bracket and the starting amount are one value
        if brackets > 0 && row.changed(5) {
            column.value = row.money(5)?;
        }
        for (i, bracket) in values.iter_mut().enumerate() {
            bracket.push(if i == 0 && !row.changed(5) {
                column.value
            } else {
                row.money(5 + i)?
            });
        }
        columns.push(column);
    }
    data.projection.columns = columns;
    data.projection.brackets = values
        .into_iter()
        .map(|values| ProjectionBracket { values })
        .collect();
    Ok(())
}

/// What applying would do, sheet by sheet
pub fn changes(current: &AppData, next: &AppData, book: &Workbook) -> Vec<Change> {
    let words = &book.meta.words;
    let old = tables(current, words, "en");
    let new = tables(next, words, "en");
    let mut out = Vec::new();
    for (read, (old, new)) in book.tables.iter().zip(old.iter().zip(&new)) {
        // The identifiers name an entry, else the whole row does
        let by_id = !matches!(
            new.sheet.kind,
            Kind::Payments | Kind::Notes | Kind::Expenses | Kind::Projection
        );
        let group = |table: &Table| -> BTreeMap<Vec<String>, Vec<Vec<String>>> {
            let mut map: BTreeMap<_, Vec<_>> = BTreeMap::new();
            for row in &table.rows {
                let all: Vec<String> = row.iter().map(text).collect();
                let key = match new.sheet.kind {
                    Kind::Expenses => all.iter().take(2).cloned().collect(),
                    Kind::Projection => all.iter().take(1).cloned().collect(),
                    Kind::Payments => all[..4].to_vec(),
                    Kind::Notes => all[..3].to_vec(),
                    _ if by_id => all[all.len() - table.sheet.hidden..].to_vec(),
                    _ => all.clone(),
                };
                map.entry(key).or_default().push(all);
            }
            map
        };
        let (old, new) = (group(old), group(new));
        let mut change = Change {
            sheet: read.sheet.title.clone(),
            ..Default::default()
        };
        for (key, rows) in &new {
            let before = old.get(key).map_or(&[][..], Vec::as_slice);
            change.added += rows.len().saturating_sub(before.len());
            if matches!(read.sheet.kind, Kind::Payments | Kind::Notes) {
                continue;
            }
            change.changed += rows.iter().zip(before).filter(|(a, b)| a != b).count();
        }
        for (key, rows) in &old {
            let after = new.get(key).map_or(0, Vec::len);
            change.removed += rows.len().saturating_sub(after);
        }
        if change.added + change.changed + change.removed > 0 {
            out.push(change);
        }
    }
    out
}

#[cfg(test)]
#[path = "workbook_tests.rs"]
mod tests;
