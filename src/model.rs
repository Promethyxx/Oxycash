// oxycash-rs - model.rs
// Direct mapping of core/model.py
use crate::money::Money;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

// --- Constants
pub const NO_VAT: &str = "none";

pub const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAI", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

pub const MNAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

// --- Primitives
fn is_false(b: &bool) -> bool {
    !*b
}

fn is_never(time: &u64) -> bool {
    *time == 0
}

fn is_zero_rate(rate: &f64) -> bool {
    *rate == 0.0
}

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

const CATEGORY_PREFIX: &str = "c_";

fn category_id_from(seed: &str) -> String {
    let digest = Sha256::digest(seed.as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{CATEGORY_PREFIX}{hex}")
}

fn is_category_id(text: &str) -> bool {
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
const LOCKED: [(&str, &str); 2] = [
    (KIND_DEBT, "cat_debt"),
    (KIND_CREDIT_CARD, "cat_credit_card"),
];

/// The categories a profile starts with, deletable, as translation keys.
const DEFAULT_CATEGORIES: [&str; 8] = [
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
enum CategoryRepr {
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
    fn seeded(seed: &str, name: String, kind: &str) -> Self {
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
    fn legacy(name: String) -> Self {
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

// --- Sections
/// One of the four lists of a month.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum Section {
    #[default]
    Income,
    Withdrawals,
    Fixed,
    Variables,
}

impl Section {
    pub const ALL: [Self; 4] = [
        Self::Income,
        Self::Withdrawals,
        Self::Fixed,
        Self::Variables,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Income => "income",
            Self::Withdrawals => "withdrawals",
            Self::Fixed => "fixed",
            Self::Variables => "variables",
        }
    }

    /// The position the interface gives a section, the last one for anything else.
    pub fn at(index: i32) -> Self {
        usize::try_from(index)
            .ok()
            .and_then(|i| Self::ALL.get(i).copied())
            .unwrap_or(Self::Variables)
    }
}

/// An unknown name reads as income, which no rebate applies to.
impl From<String> for Section {
    fn from(key: String) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.key() == key)
            .unwrap_or_default()
    }
}

impl From<Section> for String {
    fn from(section: Section) -> Self {
        section.key().to_string()
    }
}

// --- Month
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Month {
    pub name: String,
    #[serde(default)]
    #[serde(rename = "revenus")]
    pub income: Vec<Line>,
    #[serde(default)]
    #[serde(rename = "retraits")]
    pub withdrawals: Vec<Line>,
    #[serde(default, rename = "fixes")]
    pub fixed: Vec<Line>,
    #[serde(default)]
    pub variables: Vec<Line>,
}

impl Month {
    pub fn section(&self, section: Section) -> &Vec<Line> {
        match section {
            Section::Income => &self.income,
            Section::Withdrawals => &self.withdrawals,
            Section::Fixed => &self.fixed,
            Section::Variables => &self.variables,
        }
    }

    pub fn section_mut(&mut self, section: Section) -> &mut Vec<Line> {
        match section {
            Section::Income => &mut self.income,
            Section::Withdrawals => &mut self.withdrawals,
            Section::Fixed => &mut self.fixed,
            Section::Variables => &mut self.variables,
        }
    }
}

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

fn default_projet() -> String {
    "Projet".to_string()
}
fn default_true() -> bool {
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

fn default_nouveau() -> String {
    "Nouveau".to_string()
}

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

// --- Projection
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectionColumn {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    #[serde(rename = "valeur")]
    pub value: Money,
    #[serde(default)]
    pub is_income: bool,
    #[serde(default = "default_fixed")]
    pub delta_type: String, // "fixed" | "pct"
    #[serde(default)]
    pub delta_val: f64,
}

fn default_fixed() -> String {
    "fixed".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectionBracket {
    #[serde(rename = "valeurs")]
    pub values: Vec<Money>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectionConfig {
    #[serde(default)]
    #[serde(rename = "colonnes")]
    pub columns: Vec<ProjectionColumn>,
    #[serde(default)]
    #[serde(rename = "paliers")]
    pub brackets: Vec<ProjectionBracket>,
    #[serde(default = "default_n_brackets")]
    #[serde(rename = "n_paliers")]
    pub n_brackets: u32,
}

fn default_n_brackets() -> u32 {
    5
}

impl Default for ProjectionConfig {
    fn default() -> Self {
        Self {
            columns: default_projection_columns(),
            brackets: vec![],
            n_brackets: 5,
        }
    }
}

impl ProjectionColumn {
    /// Value of the line under `previous`.
    pub fn next(&self, previous: Money) -> Money {
        let previous = previous.to_f64();
        Money::from(if self.delta_type == "pct" {
            previous * (1.0 + self.delta_val / 100.0)
        } else {
            previous + self.delta_val
        })
    }
}

impl ProjectionConfig {
    /// The line following the last one, or the starting amounts of an empty table.
    pub fn next_line(&self) -> ProjectionBracket {
        let values = self
            .columns
            .iter()
            .enumerate()
            .map(|(i, column)| match self.brackets.last() {
                Some(last) => column.next(last.values.get(i).copied().unwrap_or_default()),
                None => column.value,
            })
            .collect();
        ProjectionBracket { values }
    }

    /// Rebuild the table from its first line and the increase of each column.
    pub fn generate(&mut self) {
        let lines = if self.brackets.is_empty() {
            self.n_brackets as usize
        } else {
            self.brackets.len()
        };
        if let Some(first) = self.brackets.first() {
            for (column, value) in self.columns.iter_mut().zip(&first.values) {
                column.value = *value;
            }
        }
        self.brackets.clear();
        for _ in 0..lines {
            let line = self.next_line();
            self.brackets.push(line);
        }
    }

    pub fn set_cell(&mut self, line: usize, column: usize, value: Money) {
        let Some(bracket) = self.brackets.get_mut(line) else {
            return;
        };
        if bracket.values.len() <= column {
            bracket.values.resize(column + 1, Money::ZERO);
        }
        bracket.values[column] = value;
        if line == 0
            && let Some(column) = self.columns.get_mut(column)
        {
            column.value = value;
        }
    }

    /// The starting amount of a column, also shown in the first line.
    pub fn set_start(&mut self, column: usize, value: Money) {
        if let Some(c) = self.columns.get_mut(column) {
            c.value = value;
            self.set_cell(0, column, value);
        }
    }
}

fn default_projection_columns() -> Vec<ProjectionColumn> {
    vec![
        ProjectionColumn {
            name: "Salaire".into(),
            value: Money::ZERO,
            is_income: true,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Loyer".into(),
            value: Money::ZERO,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Assurance".into(),
            value: Money::ZERO,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Frais min.".into(),
            value: Money::ZERO,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Tax/mo".into(),
            value: Money::ZERO,
            is_income: false,
            delta_type: "pct".into(),
            delta_val: 0.0,
        },
        ProjectionColumn {
            name: "Subside".into(),
            value: Money::ZERO,
            is_income: true,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
    ]
}

fn visible() -> bool {
    true
}

fn hidden() -> bool {
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Budget,
    Accounting,
}

impl Mode {
    pub const ALL: [Mode; 2] = [Mode::Budget, Mode::Accounting];

    pub fn code(self) -> &'static str {
        match self {
            Mode::Budget => "budget",
            Mode::Accounting => "accounting",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.code() == code)
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Mode::Budget => "mode_budget",
            Mode::Accounting => "mode_accounting",
        }
    }
}

/// Which tabs a profile shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tabs {
    #[serde(default = "visible")]
    pub debts: bool,
    #[serde(default = "visible")]
    pub savings: bool,
    #[serde(default = "visible")]
    pub expenses: bool,
    #[serde(default = "visible")]
    pub projection: bool,
    #[serde(default = "visible")]
    pub rebates: bool,
    #[serde(default = "visible")]
    pub rates: bool,
    #[serde(default = "visible")]
    pub categories: bool,
    #[serde(default = "visible")]
    pub charts: bool,
    #[serde(default = "hidden")]
    pub invoices: bool,
    #[serde(default = "hidden")]
    pub journal: bool,
}

impl Tabs {
    pub fn apply_mode(&mut self, mode: Mode) {
        let shown = mode == Mode::Budget;
        self.savings = shown;
        self.projection = shown;
        self.rebates = shown;
        self.invoices = !shown;
        self.journal = !shown;
    }
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            debts: true,
            savings: true,
            expenses: true,
            projection: true,
            rebates: true,
            rates: true,
            categories: true,
            charts: true,
            invoices: false,
            journal: false,
        }
    }
}

// --- AppData (root)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppData {
    #[serde(default)]
    pub months: HashMap<String, Month>,
    #[serde(default)]
    #[serde(rename = "dettes")]
    pub debts: Vec<Debt>,
    #[serde(default)]
    #[serde(rename = "epargne")]
    pub savings: SavingsData,
    #[serde(default)]
    #[serde(rename = "frais")]
    pub expenses: Expenses,
    #[serde(default)]
    #[serde(rename = "viabilite")]
    pub projection: ProjectionConfig,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<Category>,
    /// Whether the starting categories were added, so that deleting one is final
    #[serde(default, skip_serializing_if = "is_false")]
    pub categories_seeded: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vat_rates: Vec<VatRate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rebates: Vec<Rebate>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holdings: Vec<Holding>,
    /// Unset in a profile written before the tabs became per profile
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabs: Option<Tabs>,
    /// Unset in a profile written before the modes existed, which is a budget
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    /// Whether the tutorial opens with the profile, shown while unset
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tutorial: Option<bool>,
    /// Paid on each debt during the other years
    #[serde(skip)]
    pub paid_elsewhere: HashMap<String, Money>,
}

fn new_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = jiff::Timestamp::now().as_nanosecond();
    format!("{now:x}-{:x}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn fill(id: &mut String) {
    if id.is_empty() {
        *id = new_id();
    }
}

impl AppData {
    /// Give an identifier to each entry that two people could edit at once.
    pub fn assign_ids(&mut self) {
        for month in self.months.values_mut() {
            [
                &mut month.income,
                &mut month.withdrawals,
                &mut month.fixed,
                &mut month.variables,
            ]
            .into_iter()
            .flatten()
            .for_each(|line| fill(&mut line.id));
        }
        self.debts.iter_mut().for_each(|debt| fill(&mut debt.id));
        self.rebates.iter_mut().for_each(|rule| fill(&mut rule.id));
        self.holdings.iter_mut().for_each(|h| fill(&mut h.id));
        self.savings.polls.iter_mut().for_each(|p| fill(&mut p.id));
        for list in &mut self.savings.wishlists {
            fill(&mut list.id);
            list.items.iter_mut().for_each(|item| fill(&mut item.id));
        }
        for project in &mut self.savings.savings {
            fill(&mut project.id);
            project.rows.iter_mut().for_each(|row| fill(&mut row.id));
        }
    }

    /// Date the lines and debts that differ from `before`, the copy last written.
    pub fn stamp(&mut self, before: &Self, now: u64) {
        fn mark<T: Clone + Serialize>(
            entry: &mut T,
            old: Option<&T>,
            add_new: bool,
            now: u64,
            modified: fn(&mut T) -> &mut u64,
        ) {
            let undated = |mut entry: T| {
                *modified(&mut entry) = 0;
                serde_json::to_value(entry).ok()
            };
            let changed = match old {
                Some(old) => undated(entry.clone()) != undated(old.clone()),
                None => add_new,
            };
            if changed {
                *modified(entry) = now;
            } else if let Some(old) = old {
                *modified(entry) = *modified(&mut old.clone());
            }
        }

        let lines: HashMap<&str, &Line> = before
            .months
            .values()
            .flat_map(|m| [&m.income, &m.withdrawals, &m.fixed, &m.variables])
            .flatten()
            .map(|line| (line.id.as_str(), line))
            .collect();
        // Lines from before identifiers would all pass for new ones
        let add_new = !lines.contains_key("");
        for line in self.lines_mut() {
            let old = lines.get(line.id.as_str()).copied();
            mark(line, old, add_new, now, |l| &mut l.modified);
        }
        let add_new = before.debts.iter().all(|d| !d.id.is_empty());
        for debt in &mut self.debts {
            let old = before.debts.iter().find(|d| d.id == debt.id);
            mark(debt, old, add_new, now, |d| &mut d.modified);
        }
    }

    pub fn new_empty() -> Self {
        let mut data = Self::default();
        for (i, &key) in MONTHS.iter().enumerate() {
            data.months.insert(
                key.to_string(),
                Month {
                    name: MNAMES[i].to_string(),
                    ..Default::default()
                },
            );
        }
        data
    }

    pub fn mode(&self) -> Mode {
        self.mode.unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        let mut data: Self = serde_json::from_str(s)?;
        data.normalize_categories();
        Ok(data)
    }

    fn lines_mut(&mut self) -> impl Iterator<Item = &mut Line> {
        self.months
            .values_mut()
            .flat_map(|month| {
                [
                    &mut month.income,
                    &mut month.withdrawals,
                    &mut month.fixed,
                    &mut month.variables,
                ]
            })
            .flatten()
    }

    /// Lines written before categories had an identifier hold the name of their category.
    fn normalize_categories(&mut self) {
        for line in self.lines_mut() {
            if !line.category.is_empty() && !is_category_id(&line.category) {
                line.category = Category::legacy(std::mem::take(&mut line.category)).id;
            }
        }
    }

    /// The category of a line: a line paying a debt belongs to the category of that debt.
    pub fn line_category<'a>(&'a self, line: &'a Line) -> &'a str {
        let Some(id) = line.debt_id.as_deref() else {
            return &line.category;
        };
        let kind = match self.debts.iter().find(|d| d.id == id) {
            Some(debt) if debt.kind == KIND_CREDIT_CARD => KIND_CREDIT_CARD,
            _ => KIND_DEBT,
        };
        self.categories
            .iter()
            .find(|c| c.kind == kind)
            .map_or(line.category.as_str(), |c| c.id.as_str())
    }

    /// The name of a category, empty when there is none.
    pub fn category_name(&self, id: &str) -> &str {
        self.categories
            .iter()
            .find(|c| c.id == id)
            .map_or("", |c| c.name.as_str())
    }

    fn sort_categories(&mut self) {
        self.categories.sort_by_key(|c| c.name.to_lowercase());
    }

    pub fn add_category(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.categories.iter().any(|c| c.name == name) {
            return false;
        }
        self.categories.push(Category::new(name));
        self.sort_categories();
        true
    }

    pub fn add_vat_rate(&mut self, name: &str, bp: u32) -> bool {
        let name = name.trim();
        if name.is_empty() || self.vat_rates.iter().any(|r| r.name == name) {
            return false;
        }
        self.vat_rates.push(VatRate {
            id: new_id(),
            name: name.to_string(),
            bp,
        });
        true
    }

    pub fn update_vat_rate(&mut self, id: &str, name: &str, bp: u32) -> bool {
        let name = name.trim();
        if name.is_empty() || self.vat_rates.iter().any(|r| r.id != id && r.name == name) {
            return false;
        }
        let Some(rate) = self.vat_rates.iter_mut().find(|r| r.id == id) else {
            return false;
        };
        rate.name = name.to_string();
        rate.bp = bp;
        true
    }

    pub fn delete_vat_rate(&mut self, id: &str) {
        self.vat_rates.retain(|r| r.id != id);
        for category in self.categories.iter_mut().filter(|c| c.vat == id) {
            category.vat.clear();
        }
    }

    /// Without a rate, then each rate in turn, then without again.
    pub fn cycle_category_vat(&mut self, id: &str) -> bool {
        let Some(position) = self.categories.iter().position(|c| c.id == id) else {
            return false;
        };
        let current = &self.categories[position].vat;
        let next = match self.vat_rates.iter().position(|r| &r.id == current) {
            Some(i) => self.vat_rates.get(i + 1),
            None => self.vat_rates.first(),
        };
        self.categories[position].vat = next.map(|r| r.id.clone()).unwrap_or_default();
        true
    }

    /// The tax rate the amounts of a line include, in hundredths of a percent.
    pub fn line_vat_bp(&self, line: &Line) -> Option<u32> {
        if line.vat == NO_VAT {
            return None;
        }
        if let Some(rate) = self.vat_rates.iter().find(|r| r.id == line.vat) {
            return Some(rate.bp);
        }
        let id = self.line_category(line);
        let rate = &self.categories.iter().find(|c| c.id == id)?.vat;
        self.vat_rates.iter().find(|r| &r.id == rate).map(|r| r.bp)
    }

    /// The category default, then each rate in turn, then no tax, then the default again.
    pub fn cycle_line_vat(&self, current: &str) -> String {
        if current.is_empty() {
            return self
                .vat_rates
                .first()
                .map_or(NO_VAT.to_string(), |r| r.id.clone());
        }
        match self.vat_rates.iter().position(|r| r.id == current) {
            Some(i) => self
                .vat_rates
                .get(i + 1)
                .map_or(NO_VAT.to_string(), |r| r.id.clone()),
            None => String::new(),
        }
    }

    /// Text for the rate a line includes, starred when it overrides its category.
    pub fn line_vat_text(&self, line: &Line) -> String {
        let star = if line.vat.is_empty() { "" } else { " *" };
        match self.line_vat_bp(line) {
            Some(bp) => format!(
                "{} %{star}",
                VatRate {
                    id: String::new(),
                    name: String::new(),
                    bp
                }
                .percent_text()
            ),
            None => format!("—{star}"),
        }
    }

    pub fn set_category_budget(&mut self, id: &str, budget: Money) -> bool {
        let Some(category) = self.categories.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        category.budget = budget.max(Money::ZERO);
        true
    }

    pub fn rename_category(&mut self, id: &str, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.categories.iter().any(|c| c.id != id && c.name == name) {
            return false;
        }
        let Some(category) = self.categories.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        category.name = name.to_string();
        self.sort_categories();
        true
    }

    /// Make sure the locked categories exist, and give a new profile its starting categories once.
    pub fn prepare_categories(&mut self, translate: impl Fn(&str) -> String) {
        for (kind, key) in LOCKED {
            if self.categories.iter().any(|c| c.kind == kind) {
                continue;
            }
            let name = translate(key);
            let same_name =
                |c: &Category| c.kind.is_empty() && c.name.to_lowercase() == name.to_lowercase();
            match self.categories.iter_mut().find(|c| same_name(c)) {
                Some(existing) => existing.kind = kind.to_string(),
                None => self
                    .categories
                    .push(Category::seeded(&format!("kind:{kind}"), name, kind)),
            }
        }
        if !self.categories_seeded {
            for key in DEFAULT_CATEGORIES {
                let name = translate(key);
                if !self
                    .categories
                    .iter()
                    .any(|c| c.name.to_lowercase() == name.to_lowercase())
                {
                    self.categories
                        .push(Category::seeded(&format!("default:{key}"), name, ""));
                }
            }
            self.categories_seeded = true;
        }
        self.sort_categories();
    }

    pub fn delete_category(&mut self, id: &str) {
        if self.categories.iter().any(|c| c.id == id && c.locked()) {
            return;
        }
        self.categories.retain(|c| c.id != id);
        for line in self.lines_mut().filter(|l| l.category == id) {
            line.category.clear();
        }
    }
}

// --- Recurring propagation
pub fn apply_recurring(data: &mut AppData) {
    // Collect propagations first to avoid borrow conflicts
    struct Prop {
        target_key: String,
        section: Section,
        line: Line,
    }
    let mut props: Vec<Prop> = vec![];

    for (src_key, src_month) in &data.months {
        let src_mi = match MONTHS.iter().position(|&m| m == src_key.as_str()) {
            Some(i) => i,
            None => continue,
        };
        for sec in Section::ALL {
            for line in src_month.section(sec) {
                let rec = match &line.recurring {
                    Some(r) => r,
                    None => continue,
                };
                let freq = rec.freq as usize;
                let start_mi = MONTHS
                    .iter()
                    .position(|&m| m == rec.start.as_str())
                    .unwrap_or(src_mi);

                for step in 1..13 {
                    let target_mi = (start_mi + step * freq) % 12;
                    if target_mi == src_mi {
                        break;
                    }
                    let target_key = MONTHS[target_mi].to_string();
                    props.push(Prop {
                        target_key,
                        section: sec,
                        line: Line {
                            id: String::new(),
                            name: line.name.clone(),
                            bank: line.gross().0,
                            cash: line.gross().1,
                            off_bank: Money::ZERO,
                            off_cash: Money::ZERO,
                            rebate_id: String::new(),
                            payments: vec![],
                            recurring: Some(Recurring {
                                freq: rec.freq,
                                start: rec.start.clone(),
                            }),
                            debt_id: None,
                            due: shift_due(&line.due, target_mi as i32 - src_mi as i32),
                            doc_number: String::new(),
                            vat: String::new(),
                            category: line.category.clone(),
                            modified: 0,
                        },
                    });
                }
            }
        }
    }

    for p in props {
        if let Some(target_month) = data.months.get_mut(&p.target_key) {
            let sec = target_month.section_mut(p.section);
            if !sec.iter().any(|l| l.name == p.line.name) {
                sec.push(p.line);
                sec.sort_by_key(|a| a.name.to_lowercase());
            }
        }
    }
    data.apply_rebates();
}

/// The same day `months` later (or earlier), clamped to the end of the month.
pub fn shift_due(due: &str, months: i32) -> String {
    due.parse::<jiff::civil::Date>()
        .ok()
        .and_then(|date| date.checked_add(jiff::Span::new().months(months)).ok())
        .map(|date| date.to_string())
        .unwrap_or_default()
}

/// Accepts YYYY-MM-DD, DD.MM.YYYY and DD/MM/YYYY. Empty stays empty.
pub fn parse_due(input: &str) -> Option<String> {
    let input = input.trim();
    if input.is_empty() {
        return Some(String::new());
    }
    let parts: Vec<&str> = input.split(['-', '.', '/']).map(str::trim).collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let (year, month, day) = if a.len() == 4 {
        (a, b, c)
    } else if c.len() == 4 {
        (c, b, a)
    } else {
        return None;
    };
    jiff::civil::Date::new(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)
        .ok()
        .map(|date| date.to_string())
}

// --- Current month detection
pub fn detect_budget_month(month_start: u8) -> &'static str {
    month_of(jiff::ZonedDateTime::now().date(), month_start)
}

/// The budget month of a date, when each one opens on the day `month_start`,
/// or on its last day when it is shorter than that.
pub(crate) fn month_of(date: jiff::civil::Date, month_start: u8) -> &'static str {
    let opens = i32::from(month_start).min(i32::from(date.days_in_month()));
    let before = i32::from(i32::from(date.day()) < opens);
    MONTHS[(i32::from(date.month()) - 1 - before).rem_euclid(12) as usize]
}

pub fn new_debt_id(salt: usize) -> String {
    format!("d{}x{}", jiff::Timestamp::now().as_millisecond(), salt)
}

// --- Formatting
pub fn fmt(n: Money) -> String {
    let s = format!("{:.2}", n.to_f64());
    if s.ends_with("00") {
        return s[..s.len() - 3].to_string();
    }
    if s.ends_with('0') {
        return s[..s.len() - 1].to_string();
    }
    s
}

pub fn fmt_sign(n: Money) -> String {
    // No "+" prefix for positive values
    fmt(n)
}

pub fn today() -> String {
    jiff::ZonedDateTime::now().strftime("%Y-%m-%d").to_string()
}

// --- Partial export / import (debts, savings)
const DEBTS_KIND: &str = "oxycash-debts";
const SAVINGS_KIND: &str = "oxycash-savings";

#[derive(Serialize, Deserialize)]
struct DebtsExport {
    kind: String,
    #[serde(rename = "dettes")]
    debts: Vec<Debt>,
}

#[derive(Serialize, Deserialize)]
struct SavingsExport {
    kind: String,
    savings: Vec<SavingsProject>,
}

pub fn debts_to_json(list: &[Debt]) -> String {
    let e = DebtsExport {
        kind: DEBTS_KIND.to_string(),
        debts: list.to_vec(),
    };
    serde_json::to_string_pretty(&e).unwrap_or_default()
}

pub fn debts_from_json(raw: &str) -> Option<Vec<Debt>> {
    let e: DebtsExport = serde_json::from_str(raw).ok()?;
    if e.kind == DEBTS_KIND {
        Some(e.debts)
    } else {
        None
    }
}

pub fn savings_to_json(list: &[SavingsProject]) -> String {
    let e = SavingsExport {
        kind: SAVINGS_KIND.to_string(),
        savings: list.to_vec(),
    };
    serde_json::to_string_pretty(&e).unwrap_or_default()
}

pub fn savings_from_json(raw: &str) -> Option<Vec<SavingsProject>> {
    let e: SavingsExport = serde_json::from_str(raw).ok()?;
    if e.kind == SAVINGS_KIND {
        Some(e.savings)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_category_cycles_through_the_rates() {
        let mut data = AppData::new_empty();
        data.add_category("rent");
        let id = data
            .categories
            .last()
            .map(|c| c.id.clone())
            .unwrap_or_default();
        assert!(data.add_vat_rate("normal", 810));
        assert!(data.add_vat_rate("reduced", 260));
        assert!(!data.add_vat_rate("normal", 100));
        let vat = |data: &AppData| {
            data.categories
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.vat.clone())
        };
        assert!(data.cycle_category_vat(&id));
        let first = data.vat_rates[0].id.clone();
        assert_eq!(vat(&data), Some(first.clone()));
        assert!(data.cycle_category_vat(&id));
        assert!(data.cycle_category_vat(&id));
        assert_eq!(vat(&data), Some(String::new()));
        assert!(data.cycle_category_vat(&id));
        data.delete_vat_rate(&first);
        assert_eq!(vat(&data), Some(String::new()));
        assert_eq!(parse_percent("8,1 %"), Some(810));
        assert_eq!(parse_percent("120"), None);
    }

    #[test]
    fn a_line_rate_overrides_its_category() {
        let mut data = AppData::new_empty();
        data.add_vat_rate("Normal", 810);
        data.add_vat_rate("Reduced", 260);
        let mut line = Line::default();
        assert_eq!(data.line_vat_bp(&line), None);
        line.vat = data.cycle_line_vat(&line.vat);
        assert_eq!(data.line_vat_bp(&line), Some(810));
        line.vat = data.cycle_line_vat(&line.vat);
        assert_eq!(data.line_vat_bp(&line), Some(260));
        assert_eq!(data.line_vat_text(&line), "2.6 % *");
        line.vat = data.cycle_line_vat(&line.vat);
        assert_eq!(line.vat, NO_VAT);
        assert_eq!(data.line_vat_bp(&line), None);
        line.vat = data.cycle_line_vat(&line.vat);
        assert!(line.vat.is_empty());
    }

    #[test]
    fn a_category_keeps_its_budget() {
        let mut data = AppData::new_empty();
        data.add_category("rent");
        let id = data
            .categories
            .last()
            .map(|c| c.id.clone())
            .unwrap_or_default();
        assert!(data.set_category_budget(&id, 1200.0.into()));
        assert!(!data.set_category_budget("missing", 5.0.into()));
        let back = AppData::from_json(&data.to_json()).ok();
        let budget = back.and_then(|d| d.categories.into_iter().find(|c| c.id == id));
        assert_eq!(budget.map(|c| c.budget), Some(1200.0.into()));
    }

    #[test]
    fn the_accounting_mode_hides_the_budget_only_tabs() {
        let mut tabs = Tabs::default();
        tabs.apply_mode(Mode::Accounting);
        assert!(
            !tabs.savings && !tabs.projection && !tabs.rebates && tabs.invoices && tabs.journal
        );
        assert!(tabs.debts && tabs.expenses && tabs.categories && tabs.charts);
        tabs.apply_mode(Mode::Budget);
        assert_eq!(tabs, Tabs::default());
    }

    #[test]
    fn the_month_opens_on_the_chosen_day() {
        let on = |month, day, start| month_of(jiff::civil::date(2026, month, day), start);
        assert_eq!(on(3, 24, 25), "FEB");
        assert_eq!(on(3, 25, 25), "MAR");
        assert_eq!(on(3, 1, 1), "MAR");
        assert_eq!(on(1, 10, 25), "DEC");
        assert_eq!(on(2, 27, 31), "JAN");
        assert_eq!(on(2, 28, 31), "FEB");
        assert_eq!(on(4, 30, 31), "APR");
        assert_eq!(on(5, 30, 31), "APR");
        assert_eq!(month_of(jiff::civil::date(2028, 2, 28), 29), "JAN");
    }

    #[test]
    fn stored_format_is_unchanged() -> Result<(), serde_json::Error> {
        let json = r#"{"months":{"JAN":{"name":"January","revenus":[{"name":"Rent","banque":1.0,"cash":2.0,"payments":[{"date":"2026-01-01","amount":3.0,"quick":true}],"recurring":{"freq":1,"start":"JAN"},"debt_id":"d1"}],"retraits":[{"name":"Rent","banque":1.0,"cash":2.0,"payments":[{"date":"2026-01-01","amount":3.0,"quick":true}],"recurring":{"freq":1,"start":"JAN"},"debt_id":"d1"}],"fixes":[{"name":"Rent","banque":1.0,"cash":2.0,"payments":[{"date":"2026-01-01","amount":3.0,"quick":true}],"recurring":{"freq":1,"start":"JAN"},"debt_id":"d1"}],"variables":[{"name":"Rent","banque":1.0,"cash":2.0,"payments":[{"date":"2026-01-01","amount":3.0,"quick":true}],"recurring":{"freq":1,"start":"JAN"},"debt_id":"d1"}]}},"dettes":[{"id":"d1","rep":"r","creancier":"c","poursuite":"p","solde":1.0,"soldeOk":2.0,"etat":"e","date":"d"}],"epargne":{"sondages":[{"name":"n","total":1.0,"goal":2.0}],"wishlists":[{"label":"l","items":[{"name":"n","prix":1.0,"url":"u"}]}],"savings":[{"label":"l","montant":1.0,"cible":2.0,"rows":[{"name":"n","montant":1.0,"cible":2.0}],"open":true}]},"frais":{"fixes":[{"name":"n","monthly":[1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0]}],"ponctuels":[{"name":"n","monthly":[1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0]}],"retraits":[{"name":"n","monthly":[1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0,1.0]}]},"viabilite":{"colonnes":[{"name":"Loyer","valeur":1.0,"is_income":false,"delta_type":"pct","delta_val":2.0}],"paliers":[{"valeurs":[1.0]}],"n_paliers":5}}"#;
        let saved = AppData::from_json(json)?.to_json();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&saved)?,
            serde_json::from_str::<serde_json::Value>(json)?
        );
        Ok(())
    }

    #[test]
    fn keeps_the_stored_french_keys() -> Result<(), serde_json::Error> {
        let json = r#"{"months":{"JAN":{"name":"January","fixes":[{"name":"Rent"}]}},"dettes":[{"creancier":"Bank"}]}"#;
        let data = AppData::from_json(json)?;
        assert_eq!(data.debts[0].creditor, "Bank");
        assert_eq!(data.months["JAN"].fixed.len(), 1);
        let saved = data.to_json();
        assert!(saved.contains("\"creancier\"") && saved.contains("\"fixes\""));
        assert!(saved.contains("\"ponctuels\""));
        Ok(())
    }

    #[test]
    fn named_categories_are_given_a_stable_identifier() -> Result<(), serde_json::Error> {
        let json = r#"{"months":{"JAN":{"name":"January","variables":[{"name":"Bread","category":"food"}]}},"categories":["food","home"]}"#;
        let mut data = AppData::from_json(json)?;
        let id = data.categories[0].id.clone();
        assert_eq!(data.months["JAN"].variables[0].category, id);
        assert_eq!(data.category_name(&id), "food");

        assert!(data.rename_category(&id, "groceries"));
        assert_eq!(
            data.category_name(&data.months["JAN"].variables[0].category),
            "groceries"
        );

        let again = AppData::from_json(&data.to_json())?;
        assert_eq!(again.categories, data.categories);
        assert_eq!(again.months["JAN"].variables[0].category, id);
        Ok(())
    }

    #[test]
    fn a_category_cannot_take_the_name_of_another() {
        let mut data = AppData::new_empty();
        assert!(data.add_category("food"));
        assert!(!data.add_category("food"));
        assert!(data.add_category("home"));
        let home = data.categories[1].id.clone();
        assert!(!data.rename_category(&home, "food"));
        assert!(!data.rename_category(&home, "  "));
        assert!(data.rename_category(&home, "home"));
    }

    #[test]
    fn deleting_a_category_clears_it_from_the_lines() {
        let mut data = AppData::new_empty();
        data.add_category("food");
        let id = data.categories[0].id.clone();
        if let Some(month) = data.months.get_mut("JAN") {
            month.variables.push(Line {
                category: id.clone(),
                ..Line::new("Bread")
            });
        }
        data.delete_category(&id);
        assert!(data.categories.is_empty());
        assert!(data.months["JAN"].variables[0].category.is_empty());
    }

    fn english(key: &str) -> String {
        match key {
            "cat_debt" => "Debt",
            "cat_credit_card" => "Credit card",
            "cat_food" => "Food",
            other => other,
        }
        .to_string()
    }

    #[test]
    fn locked_categories_are_added_and_kept() {
        let mut data = AppData::new_empty();
        data.prepare_categories(english);
        let debt = data
            .categories
            .iter()
            .find(|c| c.kind == KIND_DEBT)
            .map(|c| c.id.clone());
        assert!(debt.is_some());
        assert!(data.categories.iter().any(|c| c.kind == KIND_CREDIT_CARD));

        let debt = debt.unwrap_or_default();
        data.delete_category(&debt);
        assert!(data.categories.iter().any(|c| c.id == debt));
        assert!(data.rename_category(&debt, "Dette"));

        let before = data.categories.clone();
        data.prepare_categories(english);
        assert_eq!(data.categories, before);
    }

    #[test]
    fn starting_categories_are_added_once_and_never_replace_yours() {
        let mut data = AppData::new_empty();
        data.add_category("Food");
        data.add_category("Debts");
        data.prepare_categories(english);
        assert_eq!(
            data.categories.iter().filter(|c| c.name == "Food").count(),
            1
        );
        assert!(data.categories.iter().any(|c| c.name == "Debts"));
        assert!(data.categories.iter().any(|c| c.name == "cat_housing"));

        let housing = data
            .categories
            .iter()
            .find(|c| c.name == "cat_housing")
            .map(|c| c.id.clone());
        data.delete_category(&housing.unwrap_or_default());
        data.prepare_categories(english);
        assert!(!data.categories.iter().any(|c| c.name == "cat_housing"));
    }

    #[test]
    fn a_category_with_the_name_of_a_locked_one_becomes_it() {
        let mut data = AppData::new_empty();
        data.add_category("debt");
        let id = data.categories[0].id.clone();
        data.prepare_categories(|key| {
            if key == "cat_debt" {
                "Debt".into()
            } else {
                english(key)
            }
        });
        let debt: Vec<_> = data
            .categories
            .iter()
            .filter(|c| c.kind == KIND_DEBT)
            .collect();
        assert_eq!(debt.len(), 1);
        assert_eq!(debt[0].id, id);
    }

    #[test]
    fn projection_follows_the_first_line_and_the_increases() {
        let column = |delta_type: &str, delta_val| ProjectionColumn {
            delta_type: delta_type.into(),
            delta_val,
            ..Default::default()
        };
        let mut table = ProjectionConfig {
            columns: vec![column("fixed", 500.0), column("pct", 10.0)],
            brackets: vec![],
            n_brackets: 3,
        };
        table.set_start(0, 5000.0.into());
        table.set_start(1, 100.0.into());
        table.generate();
        let values = |t: &ProjectionConfig| -> Vec<Vec<f64>> {
            t.brackets
                .iter()
                .map(|b| b.values.iter().map(|v| v.to_f64()).collect())
                .collect()
        };
        assert_eq!(
            values(&table),
            [[5000.0, 100.0], [5500.0, 110.0], [6000.0, 121.0]]
        );

        table.set_cell(0, 0, 4000.0.into());
        table.brackets.push(table.next_line());
        table.generate();
        assert_eq!(table.columns[0].value.to_f64(), 4000.0);
        assert_eq!(table.brackets.len(), 4);
        assert_eq!(values(&table)[3], [5500.0, 133.1]);
    }
}

#[cfg(test)]
mod stamp_tests {
    use super::*;

    #[test]
    fn only_what_changed_is_dated() {
        let mut before = AppData::new_empty();
        let month = before.months.entry("JAN".into()).or_default();
        month.fixed.push(Line::new("rent"));
        month.fixed.push(Line::new("power"));
        before.assign_ids();
        let mut now = before.clone();
        if let Some(line) = now.months.get_mut("JAN").and_then(|m| m.fixed.first_mut()) {
            line.bank = 10.0.into();
        }
        now.stamp(&before, 42);
        let dates: Vec<u64> = now.months["JAN"].fixed.iter().map(|l| l.modified).collect();
        assert_eq!(dates, [42, 0]);
    }
}
