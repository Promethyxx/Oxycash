//! A year holds its own months and expenses. Debts, savings, projection, rebates and
//! categories are shared by all of them and stay in the profile file.

use std::collections::HashMap;

use crate::config::{Config, local_data_file};
use crate::model::{AppData, MONTHS, shift_due};
use crate::money::round2;

/// The year of the data written before years existed, kept in the profile file.
pub const FIRST_YEAR: i16 = 2026;

const MAX_YEARS: i16 = 50;

/// The name under which a year of a profile is stored and synchronised.
pub fn doc(slug: &str, year: i16) -> String {
    if year == FIRST_YEAR {
        slug.to_string()
    } else {
        format!("{slug}-{year}")
    }
}

/// The profile and the year behind a document name. Slugs never hold a `-`.
pub fn split_doc(doc: &str) -> (&str, i16) {
    doc.rsplit_once('-')
        .and_then(|(slug, year)| Some((slug, year.parse().ok()?)))
        .unwrap_or((doc, FIRST_YEAR))
}

fn on_disk(cfg: &Config, slug: &str) -> impl Iterator<Item = i16> {
    (FIRST_YEAR + 1..=FIRST_YEAR + MAX_YEARS)
        .filter(move |&year| local_data_file(cfg, &doc(slug, year)).exists())
}

/// The documents of a profile present on this device.
pub fn docs(cfg: &Config, slug: &str) -> Vec<String> {
    std::iter::once(slug.to_string())
        .chain(on_disk(cfg, slug).map(|year| doc(slug, year)))
        .collect()
}

/// The years offered in the lists: up to next year, or further if there is data.
pub fn list(cfg: &Config) -> Vec<i16> {
    let next = jiff::ZonedDateTime::now().year() + 1;
    let last = on_disk(cfg, &cfg.active)
        .chain([next, cfg.year, FIRST_YEAR])
        .max()
        .unwrap_or(FIRST_YEAR);
    (FIRST_YEAR..=last).collect()
}

/// What has been paid on each debt.
pub fn debt_payments(data: &AppData) -> HashMap<String, f64> {
    let mut paid = HashMap::new();
    for month in data.months.values() {
        for lines in [
            &month.income,
            &month.withdrawals,
            &month.fixed,
            &month.variables,
        ] {
            for line in lines {
                if let Some(id) = &line.debt_id {
                    let total: &mut f64 = paid.entry(id.clone()).or_default();
                    *total = round2(*total + line.paid());
                }
            }
        }
    }
    paid
}

impl AppData {
    /// Only what belongs to the year.
    pub fn year_part(&self) -> Self {
        Self {
            months: self.months.clone(),
            expenses: self.expenses.clone(),
            ..Self::default()
        }
    }

    pub fn set_year_part(&mut self, year: Self) {
        self.months = year.months;
        self.expenses = year.expenses;
    }

    /// The shared entries of `self` around the months of `year`.
    pub fn with_year(&self, year: &Self) -> Self {
        let mut data = self.clone();
        data.set_year_part(year.year_part());
        data
    }

    /// The start of a later year: recurring lines and fixed costs, unpaid.
    pub fn next_year(&self, years: i16) -> Self {
        let mut next = Self::new_empty();
        for key in MONTHS {
            let (Some(from), Some(to)) = (self.months.get(key), next.months.get_mut(key)) else {
                continue;
            };
            for section in ["income", "withdrawals", "fixed", "variables"] {
                let lines = from.section(section).iter().filter(|line| {
                    (section == "fixed" || line.recurring.is_some())
                        && line.debt_id.is_none()
                        && line.rebate_id.is_empty()
                });
                for line in lines {
                    let mut line = line.clone();
                    (line.bank, line.cash) = line.gross();
                    (line.off_bank, line.off_cash) = (0.0, 0.0);
                    line.id.clear();
                    line.doc_number.clear();
                    line.payments.clear();
                    line.due = shift_due(&line.due, i32::from(years) * 12);
                    to.section_mut(section).push(line);
                }
            }
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Line, Payment, Recurring};

    #[test]
    fn documents_are_named_after_the_year() {
        assert_eq!(doc("home", FIRST_YEAR), "home");
        assert_eq!(doc("home", 2027), "home-2027");
        assert_eq!(split_doc("home"), ("home", FIRST_YEAR));
        assert_eq!(split_doc("my_home-2027"), ("my_home", 2027));
    }

    #[test]
    fn a_new_year_keeps_recurring_lines_and_fixed_costs_unpaid() {
        let mut data = AppData::new_empty();
        let paid = Line {
            bank: 100.0,
            due: "2026-01-15".into(),
            payments: vec![Payment {
                date: "2026-01-10".into(),
                amount: 100.0,
                quick: false,
            }],
            ..Line::new("rent")
        };
        let month = data.months.entry("JAN".into()).or_default();
        month.fixed.push(paid);
        month.variables.push(Line::new("once"));
        month.variables.push(Line {
            recurring: Some(Recurring {
                freq: 1,
                start: "JAN".into(),
            }),
            ..Line::new("phone")
        });

        let next = data.next_year(1);
        let january = next.months.get("JAN").cloned().unwrap_or_default();
        assert_eq!(january.fixed.len(), 1);
        assert!(january.fixed.iter().all(|l| l.payments.is_empty()));
        assert!(january.fixed.iter().all(|l| l.due == "2027-01-15"));
        let names: Vec<_> = january.variables.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, ["phone"]);
    }
}
