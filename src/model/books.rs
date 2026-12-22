use super::*;
use crate::money::Money;

/// What the books of a profile need beyond its months.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Books {
    /// First month of the financial year, 1 to 12, zero meaning January
    #[serde(default)]
    pub fiscal_start: u8,
    /// Financial year whose opening balance is given, zero meaning none
    #[serde(default)]
    pub opening_exercise: i16,
    #[serde(default)]
    pub opening_bank: Money,
    #[serde(default)]
    pub opening_cash: Money,
}

impl Books {
    pub fn start_month(&self) -> u8 {
        self.fiscal_start.clamp(1, 12)
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
