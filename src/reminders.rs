//! Payment due dates that are overdue or coming up.

use crate::model::{AppData, MONTHS};

pub struct Reminder {
    pub name: String,
    pub due: String,
    pub amount: f64,
    pub overdue: bool,
}

/// Unsettled expense lines due within `lead_days`, the oldest first.
pub fn due_soon(data: &AppData, today: jiff::civil::Date, lead_days: u32) -> Vec<Reminder> {
    let Ok(limit) = today.checked_add(jiff::Span::new().days(i64::from(lead_days))) else {
        return Vec::new();
    };
    let mut found: Vec<Reminder> = MONTHS
        .iter()
        .filter_map(|key| data.months.get(*key))
        .flat_map(|m| m.withdrawals.iter().chain(&m.fixed).chain(&m.variables))
        .filter(|line| !line.settled())
        .filter_map(|line| {
            let date: jiff::civil::Date = line.due.parse().ok()?;
            (date <= limit).then(|| Reminder {
                name: line.name.clone(),
                due: line.due.clone(),
                amount: if line.budget_total() > 0.0 {
                    line.remaining()
                } else {
                    0.0
                },
                overdue: date < today,
            })
        })
        .collect();
    found.sort_by(|a, b| a.due.cmp(&b.due));
    found
}

#[cfg(not(target_os = "android"))]
pub fn notify(title: String, reminders: &[Reminder], currency: &str) {
    if reminders.is_empty() {
        return;
    }
    let body = reminders
        .iter()
        .take(5)
        .map(|r| {
            format!(
                "{}  {}  {} {currency}",
                r.due,
                r.name,
                crate::model::fmt(r.amount)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    std::thread::spawn(move || {
        let shown = notify_rust::Notification::new()
            .appname("Oxycash")
            .summary(&title)
            .body(&body)
            .show();
        if let Err(e) = shown {
            eprintln!("notification: {e}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Line, Payment, parse_due, shift_due};

    fn line(name: &str, due: &str, paid: f64) -> Line {
        let mut line = Line::new(name);
        line.bank = 100.0;
        line.due = due.into();
        if paid > 0.0 {
            line.payments.push(Payment {
                date: due.into(),
                amount: paid,
                quick: false,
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
        assert_eq!(summary, [("late", 100.0, true), ("soon", 60.0, false)]);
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
