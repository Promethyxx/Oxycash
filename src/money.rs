pub fn cents(v: f64) -> i64 {
    (v * 100.0).round() as i64
}

pub fn amount(c: i64) -> f64 {
    c as f64 / 100.0
}

pub fn sum(values: impl Iterator<Item = f64>) -> f64 {
    amount(values.map(cents).sum())
}

pub fn round2(v: f64) -> f64 {
    amount(cents(v))
}

/// Split a payment total between bank and cash, proportionally to the budgeted amounts.
pub fn split(paid: f64, bank: f64, cash: f64) -> (f64, f64) {
    let (b, c) = (
        i128::from(cents(bank).max(0)),
        i128::from(cents(cash).max(0)),
    );
    let total = b + c;
    if total == 0 {
        return (0.0, 0.0);
    }
    let paid = i128::from(cents(paid));
    let bank_part = ((paid * b * 2 + total) / (total * 2)) as i64;
    (amount(bank_part), amount(paid as i64 - bank_part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_without_float_drift() {
        assert_eq!(sum([0.1, 0.2].into_iter()), 0.3);
        assert_eq!(sum(std::iter::repeat_n(0.01, 1000)), 10.0);
    }

    #[test]
    fn splits_in_proportion() {
        assert_eq!(split(150.0, 100.0, 50.0), (100.0, 50.0));
        assert_eq!(split(75.0, 100.0, 50.0), (50.0, 25.0));
        assert_eq!(split(100.0, 100.0, 50.0), (66.67, 33.33));
    }

    #[test]
    fn splits_single_source_and_empty_budget() {
        assert_eq!(split(40.0, 100.0, 0.0), (40.0, 0.0));
        assert_eq!(split(40.0, 0.0, 100.0), (0.0, 40.0));
        assert_eq!(split(40.0, 0.0, 0.0), (0.0, 0.0));
    }
}
