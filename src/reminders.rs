//! Payment due dates that are overdue or coming up.

use crate::compute::debt_stats;
use crate::i18n::tr;
use crate::model::{AppData, Line, MONTHS, parse_due};
use crate::money::Money;
use crate::settings::Config;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub struct Reminder {
    pub name: String,
    pub due: String,
    pub amount: Money,
    pub overdue: bool,
    /// Money still to come in, not to pay out
    pub incoming: bool,
}

fn expenses(data: &AppData) -> impl Iterator<Item = &Line> {
    MONTHS
        .iter()
        .filter_map(|key| data.months.get(*key))
        .flat_map(|m| m.withdrawals.iter().chain(&m.fixed).chain(&m.variables))
}

/// The due date as YYYY-MM-DD, `None` when there is none or it cannot be read.
fn due_date(line: &Line) -> Option<(String, jiff::civil::Date)> {
    let text = parse_due(&line.due)?;
    let date = text.parse().ok()?;
    Some((text, date))
}

/// The (name, due date) of the lines no reminder can be given for.
pub fn unreadable(data: &AppData) -> Vec<(&str, &str)> {
    let mut found: Vec<(&str, &str)> = expenses(data)
        .filter(|line| parse_due(&line.due).is_none())
        .map(|line| (line.name.as_str(), line.due.as_str()))
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

/// Unsettled expense lines due within `lead_days`, the oldest first.
pub fn due_soon(data: &AppData, today: jiff::civil::Date, lead_days: u32) -> Vec<Reminder> {
    let Ok(limit) = today.checked_add(jiff::Span::new().days(i64::from(lead_days))) else {
        return Vec::new();
    };
    let mut found: Vec<Reminder> = expenses(data)
        .filter(|line| !line.settled())
        .filter_map(|line| {
            let (due, date) = due_date(line)?;
            (date <= limit).then(|| Reminder {
                name: line.name.clone(),
                due,
                amount: if line.budget_total() > Money::ZERO {
                    line.remaining()
                } else {
                    Money::ZERO
                },
                overdue: date < today,
                incoming: false,
            })
        })
        .collect();
    found.sort_by(|a, b| a.due.cmp(&b.due));
    found
}

/// Unpaid invoices owed to the user and due within `lead_days`, the oldest first.
pub fn invoices_due(data: &AppData, today: jiff::civil::Date, lead_days: u32) -> Vec<Reminder> {
    let Ok(limit) = today.checked_add(jiff::Span::new().days(i64::from(lead_days))) else {
        return Vec::new();
    };
    let mut found: Vec<Reminder> = data
        .debts
        .iter()
        .filter(|debt| debt.receivable)
        .filter_map(|debt| {
            let due = parse_due(&debt.date).filter(|text| !text.is_empty())?;
            let date: jiff::civil::Date = due.parse().ok()?;
            let target = if debt.balance_ok > Money::ZERO {
                debt.balance_ok
            } else {
                debt.balance
            };
            let left = target - debt_stats(data, &debt.id).paid;
            (left > Money::ZERO && date <= limit).then(|| Reminder {
                name: [debt.creditor.as_str(), debt.rep.as_str()]
                    .iter()
                    .filter(|part| !part.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" "),
                due,
                amount: left,
                overdue: date < today,
                incoming: true,
            })
        })
        .collect();
    found.sort_by(|a, b| a.due.cmp(&b.due));
    found
}

/// The text shown for a reminder, with a plus sign for money to collect.
pub fn label(name: &str, incoming: bool) -> String {
    if incoming {
        format!("+ {name}")
    } else {
        name.to_string()
    }
}

#[cfg(target_os = "android")]
const SNAPSHOT_FILE: &str = "notify.json";
const DONE_FILE: &str = "notify_last";
const MAX_LINES: usize = 5;
#[cfg(any(target_os = "android", test))]
const DAY_SECS: i64 = 86_400;
#[cfg(any(target_os = "android", test))]
const CATCH_UP_SECS: i64 = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub due: String,
    pub amount: Money,
    #[serde(default)]
    pub incoming: bool,
}

/// Everything a notification needs, readable without opening the data files.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub enabled: bool,
    pub hour: u32,
    pub lead_days: u32,
    pub currency: String,
    pub title: String,
    pub nothing: String,
    pub channel: String,
    pub entries: Vec<Entry>,
}

pub struct Message {
    pub title: String,
    pub body: String,
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub channel: String,
}

impl Snapshot {
    /// With a profile password, only the due dates leave the encrypted files.
    pub fn new(years: &[&AppData], cfg: &Config) -> Self {
        let hidden = cfg.has_password(&cfg.active);
        let mut entries: Vec<Entry> = years
            .iter()
            .flat_map(|data| {
                let mut all = due_soon(data, jiff::civil::Date::MAX, 0);
                all.extend(invoices_due(data, jiff::civil::Date::MAX, 0));
                all
            })
            .map(|r| Entry {
                incoming: r.incoming,
                name: if hidden { String::new() } else { r.name },
                due: r.due,
                amount: if hidden { Money::ZERO } else { r.amount },
            })
            .collect();
        entries.sort_by(|a, b| a.due.cmp(&b.due));
        if hidden {
            entries.dedup_by(|a, b| a.due == b.due);
        }
        Self {
            enabled: cfg.notify_enabled,
            hour: cfg.reminder_hour,
            lead_days: cfg.reminder_days,
            currency: cfg.currency.clone(),
            title: tr(&cfg.lang, "rem_title"),
            nothing: tr(&cfg.lang, "rem_none"),
            channel: tr(&cfg.lang, "cfg_notifications"),
            entries,
        }
    }

    /// The payments overdue or due within the lead time.
    pub fn message(&self, today: jiff::civil::Date) -> Option<Message> {
        let span = jiff::Span::new().days(i64::from(self.lead_days));
        let limit = today.checked_add(span).ok()?;
        let lines: Vec<String> = self
            .entries
            .iter()
            .filter(|e| e.due.parse::<jiff::civil::Date>().is_ok_and(|d| d <= limit))
            .take(MAX_LINES)
            .map(|e| {
                if e.name.is_empty() {
                    e.due.clone()
                } else {
                    let amount = crate::model::fmt(e.amount);
                    format!(
                        "{}  {}  {amount} {}",
                        e.due,
                        label(&e.name, e.incoming),
                        self.currency
                    )
                }
            })
            .collect();
        (!lines.is_empty()).then(|| self.with_body(lines.join("\n")))
    }

    pub fn test_message(&self, today: jiff::civil::Date) -> Message {
        self.message(today)
            .unwrap_or_else(|| self.with_body(self.nothing.clone()))
    }

    fn with_body(&self, body: String) -> Message {
        Message {
            title: self.title.clone(),
            body,
            channel: self.channel.clone(),
        }
    }

    #[cfg(target_os = "android")]
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string(self).map_err(std::io::Error::other)?;
        crate::security::crypt::replace(&dir.join(SNAPSHOT_FILE), &text)
    }

    #[cfg(target_os = "android")]
    pub fn load(dir: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(dir.join(SNAPSHOT_FILE)).ok()?;
        serde_json::from_str(&text).ok()
    }
}

/// Whether today's reminder has already been shown.
pub fn is_done(dir: &Path, today: jiff::civil::Date) -> bool {
    std::fs::read_to_string(dir.join(DONE_FILE))
        .is_ok_and(|s| s.parse().is_ok_and(|d: jiff::civil::Date| d == today))
}

pub fn mark_done(dir: &Path, today: jiff::civil::Date) {
    if let Err(e) = crate::security::crypt::replace(&dir.join(DONE_FILE), &today.to_string()) {
        eprintln!("notifications: {e}");
    }
}

pub fn clear_done(dir: &Path) {
    // Nothing to clear when the file is not there
    let _ = std::fs::remove_file(dir.join(DONE_FILE));
}

/// Seconds from now, `now_secs` after midnight, until the next reminder.
#[cfg(any(target_os = "android", test))]
pub fn delay_secs(now_secs: i64, hour: u32, done_today: bool) -> i64 {
    let target = i64::from(hour) * 3600;
    if done_today {
        DAY_SECS - now_secs + target
    } else if now_secs < target {
        target - now_secs
    } else {
        CATCH_UP_SECS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Payment, shift_due};

    fn line(name: &str, due: &str, paid: f64) -> Line {
        let mut line = Line::new(name);
        line.bank = 100.0.into();
        line.due = due.into();
        if paid > 0.0 {
            line.payments.push(Payment {
                date: due.into(),
                amount: paid.into(),
                quick: false,
                bank_id: String::new(),
            });
        }
        line
    }

    #[test]
    fn lists_overdue_and_coming_unsettled_lines() {
        let mut data = AppData::new_empty();
        let month = data.months.entry("JAN".into()).or_default();
        month.fixed = vec![
            line("later", "2026-02-01", 0.0),
            line("soon", "2026-01-17", 40.0),
            line("late", "2026-01-02", 0.0),
            line("done", "2026-01-12", 100.0),
        ];
        let found = due_soon(&data, jiff::civil::date(2026, 1, 10), 7);
        let summary: Vec<_> = found
            .iter()
            .map(|r| (r.name.as_str(), r.amount, r.overdue))
            .collect();
        assert_eq!(
            summary,
            [("late", 100.0.into(), true), ("soon", 60.0.into(), false)]
        );
    }

    #[test]
    fn unpaid_invoices_join_the_reminders() {
        let mut data = AppData::new_empty();
        let debt = |id: &str, due: &str, balance: f64| crate::model::Debt {
            id: id.into(),
            creditor: "Acme".into(),
            rep: id.into(),
            balance: balance.into(),
            date: due.into(),
            receivable: true,
            ..crate::model::Debt::default()
        };
        data.debts = vec![
            debt("F1", "2026-01-02", 100.0),
            debt("F2", "2026-03-01", 100.0),
            debt("F3", "2026-01-12", 0.0),
        ];
        let found = invoices_due(&data, jiff::civil::date(2026, 1, 10), 7);
        let summary: Vec<_> = found.iter().map(|r| (r.name.as_str(), r.overdue)).collect();
        assert_eq!(summary, [("Acme F1", true)]);
        assert_eq!(label("Acme F1", true), "+ Acme F1");
    }

    #[test]
    fn accepts_typed_formats_and_reports_the_rest() {
        let mut data = AppData::new_empty();
        let month = data.months.entry("JAN".into()).or_default();
        month.fixed = vec![
            line("swiss", "12.01.2026", 0.0),
            line("broken", "soon", 0.0),
            line("none", "", 0.0),
        ];
        let found = due_soon(&data, jiff::civil::date(2026, 1, 10), 7);
        let dates: Vec<_> = found.iter().map(|r| r.due.as_str()).collect();
        assert_eq!(dates, ["2026-01-12"]);
        assert_eq!(unreadable(&data), [("broken", "soon")]);
    }

    fn snapshot(cfg: &Config) -> Snapshot {
        let mut data = AppData::new_empty();
        data.months.entry("JAN".into()).or_default().fixed = vec![
            line("rent", "2026-01-17", 0.0),
            line("tax", "2026-01-17", 0.0),
        ];
        Snapshot::new(&[&data], cfg)
    }

    #[test]
    fn message_starts_within_the_lead_time() {
        let snapshot = snapshot(&Config::default());
        let day = |d| jiff::civil::date(2026, 1, d);
        assert!(snapshot.message(day(9)).is_none());
        assert!(
            snapshot
                .message(day(10))
                .is_some_and(|m| m.body.contains("rent"))
        );
    }

    #[test]
    fn a_profile_password_keeps_names_and_amounts_out() {
        let mut cfg = Config::default();
        cfg.locks.insert(cfg.active.clone(), Default::default());
        let snapshot = snapshot(&cfg);
        assert_eq!(snapshot.entries.len(), 1);
        let message = snapshot.message(jiff::civil::date(2026, 1, 16));
        assert_eq!(message.map(|m| m.body).as_deref(), Some("2026-01-17"));
    }

    #[test]
    fn waits_for_the_hour_once_a_day() {
        assert_eq!(delay_secs(8 * 3600, 9, false), 3600);
        assert_eq!(delay_secs(10 * 3600, 9, false), 60);
        assert_eq!(delay_secs(10 * 3600, 9, true), 23 * 3600);
    }

    #[test]
    fn reads_and_shifts_dates() {
        assert_eq!(parse_due("5.3.2026").as_deref(), Some("2026-03-05"));
        assert_eq!(parse_due("2026-03-05").as_deref(), Some("2026-03-05"));
        assert_eq!(parse_due(" ").as_deref(), Some(""));
        assert_eq!(parse_due("31.02.2026"), None);
        assert_eq!(shift_due("2026-01-31", 1), "2026-02-28");
        assert_eq!(shift_due("", 1), "");
    }
}
