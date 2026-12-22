use super::*;

#[test]
fn only_what_changed_is_dated() {
    let mut before = AppData::new_empty();
    let month = before.months.entry("JAN".into()).or_default();
    month.fixed.push(Line::new("rent"));
    month.fixed.push(Line::new("power"));
    before.assign_ids();
    let mut now = before.clone();
    if let Some(line) = now.months.get_mut("JAN").and_then(|m| m.fixed.first_mut()) {
        line.bank = 10.0.into();
    }
    now.stamp(&before, 42);
    let dates: Vec<u64> = now.months["JAN"].fixed.iter().map(|l| l.modified).collect();
    assert_eq!(dates, [42, 0]);
}
