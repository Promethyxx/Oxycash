use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::iter::Sum;
use std::ops::{Add, AddAssign, Sub, SubAssign};

/// An amount of money, counted in cents. The files keep it as a decimal number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Money(i64);

impl Money {
    pub const ZERO: Self = Self(0);
    pub const MAX: Self = Self(i64::MAX);

    pub fn to_f64(self) -> f64 {
        self.0 as f64 / 100.0
    }

    /// For the fields of the interface, which only take `f32`.
    pub fn to_f32(self) -> f32 {
        self.to_f64() as f32
    }

    pub fn is_zero(&self) -> bool {
        self.0 == 0
    }

    /// The tax contained in this amount, which includes it, at `bp` hundredths of a percent.
    pub fn vat_in(self, bp: u32) -> Self {
        let rate = i128::from(bp);
        let whole = 10_000 + rate;
        let sign = if self.0 < 0 { -1 } else { 1 };
        let cents = (i128::from(self.0) * rate * 2 + sign * whole) / (2 * whole);
        Self(i64::try_from(cents).unwrap_or(0))
    }
}

/// Rounded to the cent.
impl From<f64> for Money {
    fn from(v: f64) -> Self {
        Self((v * 100.0).round() as i64)
    }
}

impl Add for Money {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self(self.0.saturating_add(other.0))
    }
}

impl Sub for Money {
    type Output = Self;
    fn sub(self, other: Self) -> Self {
        Self(self.0.saturating_sub(other.0))
    }
}

impl AddAssign for Money {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl SubAssign for Money {
    fn sub_assign(&mut self, other: Self) {
        *self = *self - other;
    }
}

impl Sum for Money {
    fn sum<I: Iterator<Item = Self>>(values: I) -> Self {
        values.fold(Self::ZERO, Add::add)
    }
}

impl Serialize for Money {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.to_f64())
    }
}

impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f64::deserialize(deserializer).map(Self::from)
    }
}

/// Split a payment total between bank and cash, proportionally to the budgeted amounts.
pub fn split(paid: Money, bank: Money, cash: Money) -> (Money, Money) {
    let (b, c) = (i128::from(bank.0.max(0)), i128::from(cash.0.max(0)));
    let total = b + c;
    if total == 0 {
        return (Money::ZERO, Money::ZERO);
    }
    let bank_part = ((i128::from(paid.0) * b * 2 + total) / (total * 2)) as i64;
    (Money(bank_part), paid - Money(bank_part))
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
pub fn parse(text: &str) -> Option<Money> {
    parse_number(text).map(Money::from)
}

const MAX_TYPED: f64 = 1e12;

#[cfg(test)]
mod tests {
    use super::*;

    fn m(v: f64) -> Money {
        v.into()
    }

    #[test]
    fn the_tax_is_taken_out_of_an_amount_that_includes_it() {
        assert_eq!(m(108.1).vat_in(810), m(8.1));
        assert_eq!(m(120.0).vat_in(2000), m(20.0));
        assert_eq!(m(-120.0).vat_in(2000), m(-20.0));
        assert_eq!(m(50.0).vat_in(0), Money::ZERO);
    }

    #[test]
    fn sums_without_float_drift() {
        assert_eq!([m(0.1), m(0.2)].into_iter().sum::<Money>(), m(0.3));
        assert_eq!(std::iter::repeat_n(m(0.01), 1000).sum::<Money>(), m(10.0));
    }

    #[test]
    fn files_keep_decimal_numbers() -> Result<(), serde_json::Error> {
        assert_eq!(serde_json::to_string(&m(1234.5))?, "1234.5");
        assert_eq!(serde_json::from_str::<Money>("12")?, m(12.0));
        assert_eq!(
            serde_json::from_str::<Money>("0.30000000000000004")?,
            m(0.3)
        );
        Ok(())
    }

    #[test]
    fn typed_amounts_are_finite_and_to_the_cent() {
        assert_eq!(parse("1'234,567"), Some(m(1234.57)));
        assert_eq!(parse(" -3.5 "), Some(m(-3.5)));
        assert_eq!(parse_number("8.125"), Some(8.125));
        for text in ["nan", "inf", "-infinity", "1e999", "1e13", "abc", ""] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn splits_in_proportion() {
        assert_eq!(split(m(150.0), m(100.0), m(50.0)), (m(100.0), m(50.0)));
        assert_eq!(split(m(75.0), m(100.0), m(50.0)), (m(50.0), m(25.0)));
        assert_eq!(split(m(100.0), m(100.0), m(50.0)), (m(66.67), m(33.33)));
    }

    #[test]
    fn splits_single_source_and_empty_budget() {
        assert_eq!(split(m(40.0), m(100.0), m(0.0)), (m(40.0), m(0.0)));
        assert_eq!(split(m(40.0), m(0.0), m(100.0)), (m(0.0), m(40.0)));
        assert_eq!(split(m(40.0), m(0.0), m(0.0)), (m(0.0), m(0.0)));
    }
}
