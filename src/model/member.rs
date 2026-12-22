use super::*;
use crate::money::Money;

/// A member or client, with the address a QR-bill needs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Member {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub street: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub number: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub zip: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub city: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub country: String,
    /// Yearly membership fee, zero for a client who is not a member
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub fee: Money,
}

impl Member {
    pub fn set(&mut self, field: &str, value: &str) {
        let value = value.trim().to_string();
        match field {
            "name" => self.name = value,
            "street" => self.street = value,
            "number" => self.number = value,
            "zip" => self.zip = value,
            "city" => self.city = value,
            "country" => self.country = value.to_uppercase(),
            "fee" => self.fee = crate::money::parse(&value).unwrap_or_default(),
            _ => {}
        }
    }
}
