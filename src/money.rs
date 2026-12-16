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

/// A number typed by the user. A file holding a non finite one cannot be read back.
pub fn parse_number(text: &str) -> Option<f64> {
    text.replace(['\'', ' '], "")
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.abs() <= MAX_TYPED)
}

/// A typed amount, to the cent.
pub fn parse(text: &str) -> Option<f64> {
    parse_number(text).map(round2)
}

const MAX_TYPED: f64 = 1e12;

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
    fn typed_amounts_are_finite_and_to_the_cent() {
        assert_eq!(parse("1'234,567"), Some(1234.57));
        assert_eq!(parse(" -3.5 "), Some(-3.5));
        assert_eq!(parse_number("8.125"), Some(8.125));
        for text in ["nan", "inf", "-infinity", "1e999", "1e13", "abc", ""] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_non_finite_amount_would_make_the_file_unreadable() -> Result<(), serde_json::Error> {
        let saved = serde_json::to_string(&f64::NAN)?;
        assert!(serde_json::from_str::<f64>(&saved).is_err());
        Ok(())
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
