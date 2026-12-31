//! A year holds its own months, expenses, rebates and projection. Debts, savings and
//! categories are shared by all of them and stay in the profile file.

use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::layout;
use crate::model::{AppData, MONTHS, Section, detect_budget_year, shift_due};
use crate::money::Money;
use crate::settings::Config;

/// The year of the data written before years existed, kept in the profile file.
pub const BASE_YEAR: i16 = 2026;

/// The years offered in the lists.
const YEARS: RangeInclusive<i16> = 2000..=2040;

/// The name under which a year of a profile is stored and synchronised.
pub fn doc(slug: &str, year: i16) -> String {
    if year == BASE_YEAR {
        slug.to_string()
    } else {
        format!("{slug}-{year}")
    }
}

/// The profile and the year behind a document name. Slugs never hold a `-`.
pub fn split_doc(doc: &str) -> (&str, i16) {
    doc.rsplit_once('-')
        .and_then(|(slug, year)| Some((slug, year.parse().ok()?)))
        .unwrap_or((doc, BASE_YEAR))
}

fn on_disk(cfg: &Config, slug: &str) -> impl Iterator<Item = i16> {
    YEARS.filter(move |&year| year != BASE_YEAR && layout::exists(cfg, &doc(slug, year)))
}

/// The documents of a profile present on this device.
pub fn docs(cfg: &Config, slug: &str) -> Vec<String> {
    std::iter::once(slug.to_string())
        .chain(on_disk(cfg, slug).map(|year| doc(slug, year)))
        .collect()
}

pub fn all() -> RangeInclusive<i16> {
    YEARS
}

/// The year to open today.
pub fn current(month_start: u8) -> i16 {
    detect_budget_year(month_start).clamp(BASE_YEAR, *YEARS.end())
}

/// Every year of a profile in one file.
#[derive(Debug, Serialize, Deserialize)]
pub struct ProfileBundle {
    #[serde(rename = "oxycash_profile")]
    pub name: String,
    pub shared: AppData,
    pub years: BTreeMap<i16, AppData>,
}

/// What has been paid on each debt.
pub fn debt_payments(data: &AppData) -> HashMap<String, Money> {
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
                    *paid.entry(id.clone()).or_default() += line.paid();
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
            rebates: self.rebates.clone(),
            projection: self.projection.clone(),
            ..Self::default()
        }
    }

    pub fn set_year_part(&mut self, year: Self) {
        self.months = year.months;
        self.expenses = year.expenses;
        self.rebates = year.rebates;
        self.projection = year.projection;
    }

    /// The shared entries of `self` around the months of `year`.
    pub fn with_year(&self, year: &Self) -> Self {
        let mut data = self.clone();
        data.set_year_part(year.year_part());
        data
    }

    /// Take from `other` each shared list that is still empty here.
    #[cfg(not(target_os = "android"))]
    pub fn fill_missing_shared(&mut self, other: &Self) {
        if self.books.is_default() {
            self.books.clone_from(&other.books);
        }
        if self.members.is_empty() {
            self.members.clone_from(&other.members);
        }
        if self.debts.is_empty() {
            self.debts.clone_from(&other.debts);
        }
        let savings = &self.savings;
        if savings.polls.is_empty() && savings.wishlists.is_empty() && savings.savings.is_empty() {
            self.savings.clone_from(&other.savings);
        }
        if self.holdings.is_empty() {
            self.holdings.clone_from(&other.holdings);
        }
        if self.categories.is_empty() {
            self.categories.clone_from(&other.categories);
        }
    }

    /// Take from `from` the rebates and the projection this year does not have yet.
    pub fn inherit_yearly(&mut self, from: &Self) {
        if self.rebates.is_empty() {
            self.rebates.clone_from(&from.rebates);
        }
        let projection = &self.projection;
        let untouched = projection
            .brackets
            .iter()
            .all(|b| b.values.iter().all(Money::is_zero))
            && projection
                .columns
                .iter()
                .all(|c| c.value.is_zero() && c.delta_val == 0.0);
        if untouched {
            self.projection.clone_from(&from.projection);
        }
    }

    /// The start of a later year: recurring lines and fixed costs, unpaid.
    pub fn next_year(&self, years: i16) -> Self {
        let mut next = Self::new_empty();
        next.rebates.clone_from(&self.rebates);
        next.projection.clone_from(&self.projection);
        for key in MONTHS {
            let (Some(from), Some(to)) = (self.months.get(key), next.months.get_mut(key)) else {
                continue;
            };
            for section in Section::ALL {
                let lines = from.section(section).iter().filter(|line| {
                    (section == Section::Fixed || line.recurring.is_some())
                        && line.debt_id.is_none()
                        && line.rebate_id.is_empty()
                });
                for line in lines {
                    let mut line = line.clone();
                    (line.bank, line.cash) = line.gross();
                    (line.off_bank, line.off_cash) = (Money::ZERO, Money::ZERO);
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
        assert_eq!(doc("home", BASE_YEAR), "home");
        assert_eq!(doc("home", 2027), "home-2027");
        assert_eq!(split_doc("home"), ("home", BASE_YEAR));
        assert_eq!(split_doc("my_home-2027"), ("my_home", 2027));
    }

    #[test]
    fn a_new_year_keeps_recurring_lines_and_fixed_costs_unpaid() {
        let mut data = AppData::new_empty();
        let paid = Line {
            bank: 100.0.into(),
            due: "2026-01-15".into(),
            payments: vec![Payment {
                date: "2026-01-10".into(),
                amount: 100.0.into(),
                quick: false,
                bank_id: String::new(),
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

    fn paid_line(name: &str, debt: Option<&str>, amount: f64) -> Line {
        Line {
            bank: amount.into(),
            debt_id: debt.map(String::from),
            payments: vec![Payment {
                date: "2026-01-10".into(),
                amount: amount.into(),
                quick: false,
                bank_id: String::new(),
            }],
            ..Line::new(name)
        }
    }

    #[test]
    fn a_suffix_that_is_not_a_year_stays_in_the_name() {
        assert_eq!(split_doc("home-abc"), ("home-abc", BASE_YEAR));
        assert_eq!(split_doc("home-2031"), ("home", 2031));
    }

    #[test]
    fn payments_are_added_up_for_each_debt() {
        let mut data = AppData::new_empty();
        let jan = data.months.entry("JAN".into()).or_default();
        jan.fixed.push(paid_line("a", Some("d1"), 30.0));
        jan.variables.push(paid_line("b", Some("d2"), 5.0));
        jan.variables.push(paid_line("c", None, 99.0));
        let feb = data.months.entry("FEB".into()).or_default();
        feb.income.push(paid_line("d", Some("d1"), 20.0));
        let paid = debt_payments(&data);
        assert_eq!(paid.len(), 2);
        assert_eq!(paid.get("d1"), Some(&50.0.into()));
        assert_eq!(paid.get("d2"), Some(&5.0.into()));
    }

    #[test]
    fn a_year_replaces_the_months_and_keeps_the_shared_lists() {
        let mut shared = AppData::new_empty();
        shared.debts.push(crate::model::Debt {
            creditor: "Bank".into(),
            ..Default::default()
        });
        let mut year = AppData::new_empty();
        year.months
            .entry("JAN".into())
            .or_default()
            .fixed
            .push(Line::new("other"));
        assert!(shared.year_part().debts.is_empty());
        let merged = shared.with_year(&year);
        assert_eq!(merged.debts.len(), 1);
        let names: Vec<_> = merged.months["JAN"]
            .fixed
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(names, ["other"]);
    }

    #[test]
    fn only_the_empty_shared_lists_are_filled() {
        let debt = |name: &str| crate::model::Debt {
            creditor: name.into(),
            ..Default::default()
        };
        let mut source = AppData::default();
        source.debts.push(debt("source"));
        source.categories.push("food".into());
        let mut target = AppData::default();
        target.debts.push(debt("mine"));
        target.fill_missing_shared(&source);
        assert_eq!(target.debts.len(), 1);
        assert_eq!(target.debts[0].creditor, "mine");
        assert_eq!(target.categories, ["food"]);
    }

    #[test]
    fn a_new_year_leaves_out_debt_and_rebate_lines() {
        let mut data = AppData::new_empty();
        let jan = data.months.entry("JAN".into()).or_default();
        jan.fixed.push(Line::new("rent"));
        jan.fixed.push(paid_line("loan", Some("d1"), 10.0));
        jan.fixed.push(Line {
            rebate_id: "r1".into(),
            ..Line::new("refund")
        });
        let next = data.next_year(2);
        let names: Vec<_> = next.months["JAN"]
            .fixed
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(names, ["rent"]);
    }

    #[test]
    fn a_profile_bundle_survives_a_round_trip() -> Result<(), serde_json::Error> {
        let bundle = ProfileBundle {
            name: "Home".into(),
            shared: AppData::new_empty(),
            years: BTreeMap::from([(2027, AppData::new_empty()), (2028, AppData::new_empty())]),
        };
        let back: ProfileBundle = serde_json::from_str(&serde_json::to_string(&bundle)?)?;
        assert_eq!(back.name, "Home");
        assert_eq!(back.years.keys().copied().collect::<Vec<_>>(), [2027, 2028]);
        assert_eq!(back.shared.months.len(), 12);
        Ok(())
    }
}
