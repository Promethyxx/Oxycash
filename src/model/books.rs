use super::*;

/// What the books of a profile need beyond its months.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Books {
    /// First month of the financial year, 1 to 12, zero meaning January
    #[serde(default)]
    pub fiscal_start: u8,
}

impl Books {
    pub fn start_month(&self) -> u8 {
        self.fiscal_start.clamp(1, 12)
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
