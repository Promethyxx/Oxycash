use super::*;

// --- Partial export / import (debts, savings)
pub(super) const DEBTS_KIND: &str = "oxycash-debts";
pub(super) const SAVINGS_KIND: &str = "oxycash-savings";

#[derive(Serialize, Deserialize)]
pub(super) struct DebtsExport {
    kind: String,
    #[serde(rename = "dettes")]
    debts: Vec<Debt>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct SavingsExport {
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
