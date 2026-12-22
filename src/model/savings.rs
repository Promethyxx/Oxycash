use super::*;

// --- Savings
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavingsPoll {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default = "default_nouveau")]
    pub name: String,
    #[serde(default)]
    pub total: Money,
    #[serde(default)]
    pub goal: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WishlistItem {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default = "default_nouveau")]
    pub name: String,
    #[serde(default)]
    #[serde(rename = "prix")]
    pub price: Money,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wishlist {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub items: Vec<WishlistItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavingsRow {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default = "default_nouveau")]
    pub name: String,
    #[serde(default)]
    #[serde(rename = "montant")]
    pub saved: Money,
    #[serde(default)]
    #[serde(rename = "cible")]
    pub target: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavingsProject {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default = "default_projet")]
    pub label: String,
    #[serde(default)]
    #[serde(rename = "montant")]
    pub saved: Money,
    #[serde(default)]
    #[serde(rename = "cible")]
    pub target: Money,
    #[serde(default)]
    pub rows: Vec<SavingsRow>,
    #[serde(default = "default_true")]
    pub open: bool,
}

pub(super) fn default_projet() -> String {
    "Projet".to_string()
}
pub(super) fn default_true() -> bool {
    true
}

impl Default for SavingsProject {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: "Projet".into(),
            saved: Money::ZERO,
            target: Money::ZERO,
            rows: vec![],
            open: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavingsData {
    #[serde(default)]
    #[serde(rename = "sondages")]
    pub polls: Vec<SavingsPoll>,
    #[serde(default)]
    pub wishlists: Vec<Wishlist>,
    #[serde(default)]
    pub savings: Vec<SavingsProject>,
}

pub(super) fn default_nouveau() -> String {
    "Nouveau".to_string()
}
