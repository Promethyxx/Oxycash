use super::*;

// --- Rates
/// A quantity of a currency or of a precious metal, the latter in troy ounces.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Holding {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// ISO 4217 code. Stored as `label`, which names the entry when two copies are merged.
    #[serde(default, rename = "label")]
    pub asset: String,
    #[serde(default)]
    pub amount: f64,
}

// --- Expenses
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExpenseEntry {
    #[serde(default = "default_nouveau")]
    pub name: String,
    /// 12 valeurs, une par mois
    pub monthly: [Money; 12],
}

impl Default for ExpenseEntry {
    fn default() -> Self {
        Self {
            name: "Nouveau".into(),
            monthly: [Money::ZERO; 12],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Expenses {
    #[serde(default, rename = "fixes")]
    pub fixed: Vec<ExpenseEntry>,
    #[serde(default, rename = "ponctuels")]
    pub occasional: Vec<ExpenseEntry>,
    #[serde(default)]
    #[serde(rename = "retraits")]
    pub withdrawals: Vec<ExpenseEntry>,
}
