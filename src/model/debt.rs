use super::*;

// --- Debts
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Debt {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default)]
    pub rep: String,
    #[serde(default, rename = "creancier")]
    pub creditor: String,
    #[serde(default)]
    #[serde(rename = "poursuite")]
    pub pursuit: String,
    #[serde(default)]
    #[serde(rename = "solde")]
    pub balance: Money,
    #[serde(default, rename = "soldeOk")]
    pub balance_ok: Money,
    #[serde(default)]
    #[serde(rename = "etat")]
    pub status: String,
    #[serde(default)]
    pub date: String,
    /// Money owed to the user instead of by the user
    #[serde(default, skip_serializing_if = "is_false")]
    pub receivable: bool,
    /// Empty for a plain debt, `credit_card` for a card
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Yearly interest in percent, charged each month on what is left
    #[serde(default, skip_serializing_if = "is_zero_rate")]
    pub rate: f64,
    /// Charged each month while something is left
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub fee: Money,
    /// Optional built-in fields turned on for this debt
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub extras: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<DebtNote>,
    /// Last change, in seconds since 1970
    #[serde(default, skip_serializing_if = "is_never")]
    pub modified: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DebtNote {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub value: String,
}
