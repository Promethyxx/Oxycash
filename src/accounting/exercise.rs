//! A financial year may start in any month, while the months stay filed by calendar year.
use std::collections::HashMap;

use crate::compute::{compute_summary, debt_charges, debt_stats};
use crate::model::{AppData, Books, Closing, MONTHS, Month};
use crate::money::Money;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Funds {
    pub bank: Money,
    pub cash: Money,
}

impl Funds {
    pub fn total(&self) -> Money {
        self.bank + self.cash
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Statement {
    pub funds: Funds,
    pub receivables: Money,
    pub debts: Money,
}

impl Statement {
    pub fn net(&self) -> Money {
        self.funds.total() + self.receivables - self.debts
    }
}

/// The money carried into a month: the opening balance and every earlier month.
/// `shown` is the year of `data.months`. None before the books begin.
pub fn carried(data: &AppData, shown: i16, at: (i16, usize)) -> Option<Funds> {
    let books = &data.books;
    let start = if books.opening_exercise == 0 {
        let first = data.other_months.keys().next().copied().unwrap_or(shown);
        (first.min(shown), 0)
    } else {
        books.months_of(books.opening_exercise).next()?
    };
    if at < start {
        return None;
    }
    let mut funds = Funds {
        bank: books.opening_bank,
        cash: books.opening_cash,
    };
    let mut add = |year: i16, months: &HashMap<String, Month>| {
        for (index, key) in MONTHS.iter().enumerate() {
            if (year, index) < start || (year, index) >= at {
                continue;
            }
            if let Some(month) = months.get(*key) {
                let summary = compute_summary(month);
                funds.bank += summary.balance_b;
                funds.cash += summary.balance_c;
            }
        }
    };
    add(shown, &data.months);
    for (&year, months) in &data.other_months {
        if year != shown {
            add(year, months);
        }
    }
    Some(funds)
}

pub fn month_at(data: &AppData, shown: i16, (year, month): (i16, usize)) -> Option<&Month> {
    let months = if year == shown {
        &data.months
    } else {
        data.other_months.get(&year)?
    };
    months.get(*MONTHS.get(month)?)
}

/// The money, the receivables and the debts at the end of a financial year.
pub fn statement(data: &AppData, shown: i16, exercise: i16) -> Statement {
    let end = data
        .books
        .months_of(exercise)
        .last()
        .map(|(year, month)| (year + (month / 11) as i16, (month + 1) % 12));
    let mut statement = Statement {
        funds: end
            .and_then(|end| carried(data, shown, end))
            .unwrap_or_default(),
        ..Statement::default()
    };
    for debt in &data.debts {
        let target = if debt.balance_ok > Money::ZERO {
            debt.balance_ok
        } else {
            debt.balance
        };
        let charges = debt_charges(data, debt, MONTHS.len() - 1).total;
        let left = (target + charges - debt_stats(data, &debt.id).paid).max(Money::ZERO);
        if debt.receivable {
            statement.receivables += left;
        } else {
            statement.debts += left;
        }
    }
    statement
}

impl Books {
    /// The calendar year in which the financial year holding this month begins.
    pub fn exercise_of(&self, year: i16, month: usize) -> i16 {
        if month + 1 >= usize::from(self.start_month()) {
            year
        } else {
            year - 1
        }
    }

    /// The twelve months of a financial year, as calendar year and month index.
    pub fn months_of(&self, exercise: i16) -> impl Iterator<Item = (i16, usize)> {
        let first = usize::from(self.start_month()) - 1;
        (first..first + 12).map(move |m| (exercise + (m / 12) as i16, m % 12))
    }

    pub fn closed_on(&self, exercise: i16) -> Option<&str> {
        self.closed
            .iter()
            .find(|c| c.exercise == exercise && c.reopened.is_empty())
            .map(|c| c.date.as_str())
    }

    pub fn is_closed(&self, year: i16, month: usize) -> bool {
        self.closed_on(self.exercise_of(year, month)).is_some()
    }

    pub fn close(&mut self, exercise: i16, date: String) {
        if self.closed_on(exercise).is_none() {
            self.closed.push(Closing {
                exercise,
                date,
                reopened: String::new(),
            });
        }
    }

    pub fn reopen(&mut self, exercise: i16, date: &str) {
        for closing in &mut self.closed {
            if closing.exercise == exercise && closing.reopened.is_empty() {
                closing.reopened = date.to_string();
            }
        }
    }

    pub fn exercise_label(&self, exercise: i16) -> String {
        if self.start_month() == 1 {
            exercise.to_string()
        } else {
            format!("{exercise}/{}", exercise + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_year_from_august_spans_two_calendar_years() {
        let books = Books {
            fiscal_start: 8,
            ..Books::default()
        };
        assert_eq!(books.exercise_of(2026, 7), 2026);
        assert_eq!(books.exercise_of(2027, 6), 2026);
        let months: Vec<_> = books.months_of(2026).collect();
        assert_eq!(months.first(), Some(&(2026, 7)));
        assert_eq!(months.last(), Some(&(2027, 6)));
        assert_eq!(books.exercise_label(2026), "2026/2027");
        assert_eq!(Books::default().exercise_label(2026), "2026");
    }

    #[test]
    fn the_balance_is_carried_from_the_opening() {
        let mut data = AppData::new_empty();
        data.books.opening_exercise = 2026;
        data.books.opening_bank = 100.0.into();
        let mut march = Month::default();
        let mut line = crate::model::Line {
            bank: 50.0.into(),
            ..Default::default()
        };
        line.payments.push(crate::model::Payment {
            amount: 50.0.into(),
            date: String::new(),
            quick: false,
            bank_id: String::new(),
        });
        march.income.push(line);
        data.months.insert("MAR".into(), march);
        let before = carried(&data, 2026, (2026, 2)).unwrap_or_default();
        assert_eq!(before.total(), 100.0.into());
        let after = carried(&data, 2026, (2026, 3)).unwrap_or_default();
        assert_eq!(after.total(), 150.0.into());
        assert_eq!(statement(&data, 2026, 2026).net(), 150.0.into());
        assert_eq!(carried(&data, 2026, (2025, 11)), None);
    }
}
