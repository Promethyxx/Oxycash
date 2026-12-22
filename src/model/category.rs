use super::*;

pub(super) const CATEGORY_PREFIX: &str = "c_";

pub(super) fn category_id_from(seed: &str) -> String {
    let digest = Sha256::digest(seed.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{CATEGORY_PREFIX}{hex}")
}

pub(super) fn is_category_id(text: &str) -> bool {
    text.strip_prefix(CATEGORY_PREFIX).is_some_and(|hex| {
        hex.len() == 16
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

pub const KIND_DEBT: &str = "debt";
pub const KIND_CREDIT_CARD: &str = "credit_card";

/// The categories every profile has and cannot delete, with the translation of their first name.
pub(super) const LOCKED: [(&str, &str); 2] = [
    (KIND_DEBT, "cat_debt"),
    (KIND_CREDIT_CARD, "cat_credit_card"),
];

/// The categories a profile starts with, deletable, as translation keys.
pub(super) const DEFAULT_CATEGORIES: [&str; 8] = [
    "cat_housing",
    "cat_food",
    "cat_transport",
    "cat_health",
    "cat_leisure",
    "cat_subscriptions",
    "cat_insurance",
    "cat_taxes",
];

/// A category of expenses. Lines point to it by `id`, so it can be renamed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "CategoryRepr")]
pub struct Category {
    pub id: String,
    pub name: String,
    /// Set on the categories that cannot be deleted
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// What the category may cost over a year, zero when none is set
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub budget: Money,
    /// The tax rate its amounts include, none when empty
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vat: String,
}

/// A tax rate in hundredths of a percent, so that 8.1 % is 810.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatRate {
    pub id: String,
    pub name: String,
    pub bp: u32,
}

impl VatRate {
    pub fn percent_text(&self) -> String {
        if self.bp.is_multiple_of(100) {
            (self.bp / 100).to_string()
        } else {
            format!("{}", f64::from(self.bp) / 100.0)
        }
    }
}

pub fn parse_percent(text: &str) -> Option<u32> {
    let value = crate::money::parse_number(text.trim().trim_end_matches('%'))?;
    (0.0..=100.0)
        .contains(&value)
        .then(|| (value * 100.0).round() as u32)
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum CategoryRepr {
    Name(String),
    Full {
        #[serde(default)]
        id: String,
        name: String,
        #[serde(default)]
        kind: String,
        #[serde(default)]
        budget: Money,
        #[serde(default)]
        vat: String,
    },
}

impl From<CategoryRepr> for Category {
    fn from(repr: CategoryRepr) -> Self {
        match repr {
            CategoryRepr::Full {
                id,
                name,
                kind,
                budget,
                vat,
            } if is_category_id(&id) => Self {
                id,
                name,
                kind,
                budget,
                vat,
            },
            CategoryRepr::Full {
                name,
                kind,
                budget,
                vat,
                ..
            } => Self {
                kind,
                budget,
                vat,
                ..Self::legacy(name)
            },
            CategoryRepr::Name(name) => Self::legacy(name),
        }
    }
}

impl Category {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            id: category_id_from(&new_id()),
            name: name.into(),
            kind: String::new(),
            budget: Money::ZERO,
            vat: String::new(),
        }
    }

    /// The identifier depends on `seed` alone, so devices that make it on their own agree.
    pub(super) fn seeded(seed: &str, name: String, kind: &str) -> Self {
        Self {
            id: category_id_from(seed),
            name,
            kind: kind.to_string(),
            budget: Money::ZERO,
            vat: String::new(),
        }
    }

    pub fn locked(&self) -> bool {
        !self.kind.is_empty()
    }

    /// The categories written before they had an identifier get one made from their name,
    /// so that every file and every device agrees on it.
    pub(super) fn legacy(name: String) -> Self {
        Self::seeded(&format!("category:{name}"), name, "")
    }
}

impl From<&str> for Category {
    fn from(name: &str) -> Self {
        Self::new(name)
    }
}

impl PartialEq<&str> for Category {
    fn eq(&self, other: &&str) -> bool {
        self.name == *other
    }
}
