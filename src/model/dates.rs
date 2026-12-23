use super::*;

// --- Recurring propagation
pub fn apply_recurring(data: &mut AppData) {
    // Collect propagations first to avoid borrow conflicts
    struct Prop {
        target_key: String,
        section: Section,
        line: Line,
    }
    let mut props: Vec<Prop> = vec![];

    for (src_key, src_month) in &data.months {
        let src_mi = match MONTHS.iter().position(|&m| m == src_key.as_str()) {
            Some(i) => i,
            None => continue,
        };
        for sec in Section::ALL {
            for line in src_month.section(sec) {
                let rec = match &line.recurring {
                    Some(r) => r,
                    None => continue,
                };
                let freq = rec.freq as usize;
                let start_mi = MONTHS
                    .iter()
                    .position(|&m| m == rec.start.as_str())
                    .unwrap_or(src_mi);

                for step in 1..13 {
                    let target_mi = (start_mi + step * freq) % 12;
                    if target_mi == src_mi {
                        break;
                    }
                    let target_key = MONTHS[target_mi].to_string();
                    props.push(Prop {
                        target_key,
                        section: sec,
                        line: Line {
                            id: String::new(),
                            name: line.name.clone(),
                            bank: line.gross().0,
                            cash: line.gross().1,
                            off_bank: Money::ZERO,
                            off_cash: Money::ZERO,
                            rebate_id: String::new(),
                            payments: vec![],
                            recurring: Some(Recurring {
                                freq: rec.freq,
                                start: rec.start.clone(),
                            }),
                            debt_id: None,
                            due: shift_due(&line.due, target_mi as i32 - src_mi as i32),
                            doc_number: String::new(),
                            vat: String::new(),
                            category: line.category.clone(),
                            modified: 0,
                        },
                    });
                }
            }
        }
    }

    for p in props {
        if let Some(target_month) = data.months.get_mut(&p.target_key) {
            let sec = target_month.section_mut(p.section);
            if !sec.iter().any(|l| l.name == p.line.name) {
                sec.push(p.line);
                sec.sort_by_key(|a| a.name.to_lowercase());
            }
        }
    }
    data.apply_rebates();
}

/// The same day `months` later (or earlier), clamped to the end of the month.
pub fn shift_due(due: &str, months: i32) -> String {
    due.parse::<jiff::civil::Date>()
        .ok()
        .and_then(|date| date.checked_add(jiff::Span::new().months(months)).ok())
        .map(|date| date.to_string())
        .unwrap_or_default()
}

/// Accepts YYYY-MM-DD, DD.MM.YYYY and DD/MM/YYYY. Empty stays empty.
pub fn parse_due(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return Some(String::new());
    }
    let parts: Vec<&str> = input.split(['-', '.', '/']).map(str::trim).collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let (year, month, day) = if a.len() == 4 {
        (a, b, c)
    } else if c.len() == 4 {
        (c, b, a)
    } else {
        return None;
    };
    jiff::civil::Date::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)
        .ok()
        .map(|date| date.to_string())
}

// --- Current month detection
pub fn detect_budget_month(month_start: u8) -> &'static str {
    month_of(jiff::ZonedDateTime::now().date(), month_start)
}

pub fn detect_budget_year(month_start: u8) -> i16 {
    year_of(jiff::ZonedDateTime::now().date(), month_start)
}

/// The year of the budget month of a date: early January can still belong
/// to the December of the year before.
pub(crate) fn year_of(date: jiff::civil::Date, month_start: u8) -> i16 {
    if date.month() == 1 && month_of(date, month_start) == "DEC" {
        date.year() - 1
    } else {
        date.year()
    }
}

/// The budget month of a date, when each one opens on the day `month_start`,
/// or on its last day when it is shorter than that.
pub(crate) fn month_of(date: jiff::civil::Date, month_start: u8) -> &'static str {
    let opens = i32::from(month_start).min(i32::from(date.days_in_month()));
    let before = i32::from(i32::from(date.day()) < opens);
    MONTHS[(i32::from(date.month()) - 1 - before).rem_euclid(12) as usize]
}

pub fn new_debt_id(salt: usize) -> String {
    format!("d{}x{}", jiff::Timestamp::now().as_millisecond(), salt)
}

// --- Formatting
pub fn fmt(n: Money) -> String {
    let s = format!("{:.2}", n.to_f64());
    if s.ends_with("00") {
        return s[..s.len() - 3].to_string();
    }
    if s.ends_with('0') {
        return s[..s.len() - 1].to_string();
    }
    s
}

pub fn fmt_sign(n: Money) -> String {
    // No "+" prefix for positive values
    fmt(n)
}

pub fn today() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m-%d").to_string()
}
