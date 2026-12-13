// oxycash-rs - model.rs
// Direct mapping of core/model.py
use crate::money;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// --- Constants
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Payment {
    pub date: String, // YYYY-MM-DD
    pub amount: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub quick: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Recurring {
    pub freq: u32,     // en mois
    pub start: String, // month key e.g. "JAN"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Line {
    pub name: String,
    #[serde(default)]
    pub banque: f64,
    #[serde(default)]
    pub cash: f64,
    #[serde(default)]
    pub payments: Vec<Payment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurring: Option<Recurring>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub debt_id: Option<String>,
}

impl Line {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            banque: 0.0,
            cash: 0.0,
            payments: vec![],
            recurring: None,
            debt_id: None,
        }
    }

    /// Sum of recorded payments
    pub fn etat(&self) -> f64 {
        money::sum(self.payments.iter().map(|p| p.amount))
    }

    /// Remaining budget
    pub fn solde(&self) -> f64 {
        money::amount(
            money::cents(self.banque) + money::cents(self.cash) - money::cents(self.etat()),
        )
    }
}

// --- Month
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Month {
    pub name: String,
    #[serde(default)]
    pub revenus: Vec<Line>,
    #[serde(default)]
    pub retraits: Vec<Line>,
    #[serde(default, rename = "fixes")]
    pub fixed: Vec<Line>,
    #[serde(default)]
    pub variables: Vec<Line>,
}

impl Month {
    pub fn section(&self, key: &str) -> &Vec<Line> {
        match key {
            "revenus" => &self.revenus,
            "retraits" => &self.retraits,
            "fixes" => &self.fixed,
            "variables" => &self.variables,
            _ => {
                eprintln!("section: unknown key '{}'", key);
                &self.variables
            }
        }
    }

    pub fn section_mut(&mut self, key: &str) -> &mut Vec<Line> {
        match key {
            "revenus" => &mut self.revenus,
            "retraits" => &mut self.retraits,
            "fixes" => &mut self.fixed,
            "variables" => &mut self.variables,
            _ => {
                eprintln!("section_mut: unknown key '{}'", key);
                &mut self.variables
            }
        }
    }
}

// --- Debts
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Dette {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(default)]
    pub rep: String,
    #[serde(default, rename = "creancier")]
    pub creditor: String,
    #[serde(default)]
    pub poursuite: String,
    #[serde(default)]
    pub solde: f64,
    #[serde(default, rename = "soldeOk")]
    pub solde_ok: f64,
    #[serde(default)]
    pub etat: String,
    #[serde(default)]
    pub date: String,
}

// --- Savings
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpargneSondage {
    #[serde(default = "default_nouveau")]
    pub name: String,
    #[serde(default)]
    pub total: f64,
    #[serde(default)]
    pub goal: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpargneAchat {
    #[serde(default = "default_nouveau")]
    pub name: String,
    #[serde(default)]
    pub prix: f64,
    #[serde(default)]
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wishlist {
    pub label: String,
    #[serde(default)]
    pub items: Vec<EpargneAchat>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SavingsRow {
    #[serde(default = "default_nouveau")]
    pub name: String,
    #[serde(default)]
    pub montant: f64,
    #[serde(default)]
    pub cible: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavingsProject {
    #[serde(default = "default_projet")]
    pub label: String,
    #[serde(default)]
    pub montant: f64,
    #[serde(default)]
    pub cible: f64,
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
            label: "Projet".into(),
            montant: 0.0,
            cible: 0.0,
            rows: vec![],
            open: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Epargne {
    #[serde(default)]
    pub sondages: Vec<EpargneSondage>,
    #[serde(default)]
    pub wishlists: Vec<Wishlist>,
    #[serde(default)]
    pub savings: Vec<SavingsProject>,
}

fn default_nouveau() -> String {
    "Nouveau".to_string()
}

// --- Expenses
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FraisLine {
    #[serde(default = "default_nouveau")]
    pub name: String,
    /// 12 valeurs, une par mois
    pub monthly: [f64; 12],
}

impl Default for FraisLine {
    fn default() -> Self {
        Self {
            name: "Nouveau".into(),
            monthly: [0.0; 12],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Frais {
    #[serde(default, rename = "fixes")]
    pub fixed: Vec<FraisLine>,
    #[serde(default, rename = "ponctuels")]
    pub occasional: Vec<FraisLine>,
    #[serde(default)]
    pub retraits: Vec<FraisLine>,
}

// --- Viability
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ViabiliteColonne {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub valeur: f64,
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
pub struct ViabilitePalier {
    pub valeurs: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViabiliteConfig {
    #[serde(default)]
    pub colonnes: Vec<ViabiliteColonne>,
    #[serde(default)]
    pub paliers: Vec<ViabilitePalier>,
    #[serde(default = "default_n_paliers")]
    pub n_paliers: u32,
}

fn default_n_paliers() -> u32 {
    5
}

impl Default for ViabiliteConfig {
    fn default() -> Self {
        Self {
            colonnes: default_viabilite_colonnes(),
            paliers: vec![],
            n_paliers: 5,
        }
    }
}

fn default_viabilite_colonnes() -> Vec<ViabiliteColonne> {
    vec![
        ViabiliteColonne {
            name: "Salaire".into(),
            valeur: 0.0,
            is_income: true,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ViabiliteColonne {
            name: "Loyer".into(),
            valeur: 0.0,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ViabiliteColonne {
            name: "Assurance".into(),
            valeur: 0.0,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ViabiliteColonne {
            name: "Frais min.".into(),
            valeur: 0.0,
            is_income: false,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
        ViabiliteColonne {
            name: "Tax/mo".into(),
            valeur: 0.0,
            is_income: false,
            delta_type: "pct".into(),
            delta_val: 0.0,
        },
        ViabiliteColonne {
            name: "Subside".into(),
            valeur: 0.0,
            is_income: true,
            delta_type: "fixed".into(),
            delta_val: 0.0,
        },
    ]
}

// --- AppData (root)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppData {
    #[serde(default)]
    pub months: HashMap<String, Month>,
    #[serde(default)]
    pub dettes: Vec<Dette>,
    #[serde(default)]
    pub epargne: Epargne,
    #[serde(default)]
    pub frais: Frais,
    #[serde(default)]
    pub viabilite: ViabiliteConfig,
}

impl AppData {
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

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(s)
    }
}

// --- Recurring propagation
pub fn apply_recurring(data: &mut AppData) {
    // Collect propagations first to avoid borrow conflicts
    struct Prop {
        target_key: String,
        section: String,
        line: Line,
    }
    let mut props: Vec<Prop> = vec![];

    for (src_key, src_month) in &data.months {
        let src_mi = match MONTHS.iter().position(|&m| m == src_key.as_str()) {
            Some(i) => i,
            None => continue,
        };
        for sec in &["revenus", "retraits", "fixes", "variables"] {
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
                        section: sec.to_string(),
                        line: Line {
                            name: line.name.clone(),
                            banque: line.banque,
                            cash: line.cash,
                            payments: vec![],
                            recurring: Some(Recurring {
                                freq: rec.freq,
                                start: rec.start.clone(),
                            }),
                            debt_id: None,
                        },
                    });
                }
            }
        }
    }

    for p in props {
        if let Some(target_month) = data.months.get_mut(&p.target_key) {
            let sec = target_month.section_mut(&p.section);
            if !sec.iter().any(|l| l.name == p.line.name) {
                sec.push(p.line);
                sec.sort_by_key(|a| a.name.to_lowercase());
            }
        }
    }
}

// --- Current month detection
pub fn detect_budget_month() -> &'static str {
    let now = jiff::ZonedDateTime::now();
    let mi = if now.day() < 25 {
        (now.month() as i32 - 2).rem_euclid(12) as usize
    } else {
        (now.month() - 1) as usize
    };
    MONTHS[mi]
}

pub fn new_debt_id(salt: usize) -> String {
    format!("d{}x{}", jiff::Timestamp::now().as_millisecond(), salt)
}

// --- Formatting
pub fn fmt(n: f64) -> String {
    // Treat near-zero as 0 to avoid "-0"
    let v = if n.abs() < 0.01 { 0.0 } else { n };
    let s = format!("{:.2}", v);
    if s.ends_with("00") {
        return s[..s.len() - 3].to_string();
    }
    if s.ends_with('0') {
        return s[..s.len() - 1].to_string();
    }
    s
}

pub fn fmt_sign(n: f64) -> String {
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
    dettes: Vec<Dette>,
}

#[derive(Serialize, Deserialize)]
struct SavingsExport {
    kind: String,
    savings: Vec<SavingsProject>,
}

pub fn debts_to_json(list: &[Dette]) -> String {
    let e = DebtsExport {
        kind: DEBTS_KIND.to_string(),
        dettes: list.to_vec(),
    };
    serde_json::to_string_pretty(&e).unwrap_or_default()
}

pub fn debts_from_json(raw: &str) -> Option<Vec<Dette>> {
    let e: DebtsExport = serde_json::from_str(raw).ok()?;
    if e.kind == DEBTS_KIND {
        Some(e.dettes)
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
    fn keeps_the_stored_french_keys() -> Result<(), serde_json::Error> {
        let json = r#"{"months":{"JAN":{"name":"January","fixes":[{"name":"Rent"}]}},"dettes":[{"creancier":"Bank"}]}"#;
        let data = AppData::from_json(json)?;
        assert_eq!(data.dettes[0].creditor, "Bank");
        assert_eq!(data.months["JAN"].fixed.len(), 1);
        let saved = data.to_json();
        assert!(saved.contains("\"creancier\"") && saved.contains("\"fixes\""));
        assert!(saved.contains("\"ponctuels\""));
        Ok(())
    }
}
