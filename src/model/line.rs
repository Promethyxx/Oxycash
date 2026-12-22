use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Payment {
    pub date: String, // YYYY-MM-DD
    pub amount: Money,
    #[serde(default, skip_serializing_if = "is_false")]
    pub quick: bool,
    /// Set on a payment read from a bank statement, so that it is not imported twice
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bank_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Recurring {
    pub freq: u32,     // en mois
    pub start: String, // month key e.g. "JAN"
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Line {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    pub name: String,
    #[serde(default, rename = "banque")]
    pub bank: Money,
    #[serde(default)]
    pub cash: Money,
    #[serde(default)]
    pub payments: Vec<Payment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurring: Option<Recurring>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debt_id: Option<String>,
    /// Payment due date, YYYY-MM-DD
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub due: String,
    /// Invoice or receipt number
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub doc_number: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// Rate id overriding the category default, or `NO_VAT`
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub vat: String,
    /// Discount already taken off `bank` and `cash`
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub off_bank: Money,
    #[serde(default, skip_serializing_if = "Money::is_zero")]
    pub off_cash: Money,
    /// Set on the income line a refund creates
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rebate_id: String,
    /// Last change, in seconds since 1970
    #[serde(default, skip_serializing_if = "is_never")]
    pub modified: u64,
}

/// A discount or refund on the bills carrying a name.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Rebate {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub section: Section,
    #[serde(default)]
    pub refund: bool,
    pub value: f64,
    #[serde(default)]
    pub percent: bool,
    pub freq: u32,
    pub start: String,
}

impl Line {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            payments: vec![],
            ..Self::default()
        }
    }

    /// Nothing left to pay
    pub fn settled(&self) -> bool {
        if self.bank.is_zero() && self.cash.is_zero() {
            !self.payments.is_empty() || self.off_bank > Money::ZERO || self.off_cash > Money::ZERO
        } else {
            self.remaining() <= Money::ZERO
        }
    }

    /// Sum of recorded payments
    pub fn paid(&self) -> Money {
        self.payments.iter().map(|p| p.amount).sum()
    }

    /// Budgeted (bank, cash). An unbudgeted line counts for what was paid, on the bank side.
    pub fn budget(&self) -> (Money, Money) {
        if self.bank.is_zero() && self.cash.is_zero() {
            (self.paid(), Money::ZERO)
        } else {
            (self.bank, self.cash)
        }
    }

    pub fn budget_total(&self) -> Money {
        let (bank, cash) = self.budget();
        bank + cash
    }

    /// Remaining budget
    pub fn remaining(&self) -> Money {
        self.bank + self.cash - self.paid()
    }
}
