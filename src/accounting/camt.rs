//! The XML account statements of ISO 20022: camt.053, and camt.054 for the details.
use std::collections::HashMap;

use roxmltree::Node;

use crate::files::import::{Operation, identifier, label_of, parse_date};
use crate::money::Money;

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|c| c.tag_name().name() == name)
}

fn at<'a, 'i>(node: Node<'a, 'i>, path: &[&str]) -> Option<Node<'a, 'i>> {
    path.iter().try_fold(node, |node, name| child(node, name))
}

fn text<'a>(node: Node<'a, '_>, path: &[&str]) -> Option<&'a str> {
    at(node, path)?
        .text()
        .map(str::trim)
        .filter(|t| !t.is_empty())
}

fn all<'a, 'i>(node: Node<'a, 'i>, name: &str) -> impl Iterator<Item = Node<'a, 'i>> {
    node.descendants()
        .filter(move |n| n.tag_name().name() == name)
}

fn amount(node: Node) -> Option<f64> {
    text(node, &["Amt"])
        .or_else(|| text(node, &["AmtDtls", "TxAmt", "Amt"]))?
        .parse()
        .ok()
}

fn is_debit(node: Node) -> Option<bool> {
    text(node, &["CdtDbtInd"]).map(|i| i == "DBIT")
}

/// The other party, then what the payment says about itself.
fn label(entry: Node, detail: Option<Node>, debit: bool) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(detail) = detail {
        let party = if debit { "Cdtr" } else { "Dbtr" };
        parts.extend(
            text(detail, &["RltdPties", party, "Nm"])
                .or_else(|| text(detail, &["RltdPties", party, "Pty", "Nm"])),
        );
        parts.extend(
            text(detail, &["RmtInf", "Ustrd"])
                .or_else(|| text(detail, &["RmtInf", "Strd", "CdtrRefInf", "Ref"])),
        );
    }
    if parts.is_empty() {
        parts.extend(text(entry, &["AddtlNtryInf"]));
    }
    label_of(&parts.join(" "))
}

fn reference<'a>(entry: Node<'a, '_>) -> Option<&'a str> {
    text(entry, &["AcctSvcrRef"]).or_else(|| text(entry, &["NtryRef"]))
}

fn entry_operations(account: &str, entry: Node) -> Vec<Operation> {
    let pending = text(entry, &["Sts", "Cd"]).or_else(|| text(entry, &["Sts"]));
    let booked = [["BookgDt", "Dt"], ["BookgDt", "DtTm"], ["ValDt", "Dt"]]
        .iter()
        .find_map(|path| parse_date(text(entry, path)?));
    let (Some(date), Some(total), Some(debit)) = (booked, amount(entry), is_debit(entry)) else {
        return Vec::new();
    };
    if pending == Some("PDNG") {
        return Vec::new();
    }
    let reference = reference(entry);
    let details: Vec<Node> = all(entry, "TxDtls").collect();
    // A collective entry is split only when its parts add up to it
    let parts: Option<Vec<f64>> = details.iter().map(|d| amount(*d)).collect();
    let split = parts.filter(|p| p.len() > 1 && (p.iter().sum::<f64>() - total).abs() < 0.005);
    let make = |index: usize, value: f64, debit: bool, detail: Option<Node>| {
        let money = Money::from(if debit { -value } else { value });
        let label = label(entry, detail, debit);
        let id = match reference {
            Some(reference) => identifier(&[account, reference, &index.to_string()]),
            None => identifier(&[
                account,
                &date.to_string(),
                &format!("{money:?}"),
                &label,
                &index.to_string(),
            ]),
        };
        Operation {
            date,
            label,
            amount: money,
            id,
            former_id: String::new(),
        }
    };
    match split {
        Some(parts) => details
            .iter()
            .zip(parts)
            .enumerate()
            .map(|(i, (d, value))| make(i, value, is_debit(*d).unwrap_or(debit), Some(*d)))
            .collect(),
        None => vec![make(0, total, debit, details.first().copied())],
    }
}

pub fn read(text_of_file: &str) -> Vec<Operation> {
    let Ok(document) = roxmltree::Document::parse(text_of_file) else {
        return Vec::new();
    };
    let root = document.root_element();
    let account = all(root, "Acct")
        .find_map(|a| text(a, &["Id", "IBAN"]))
        .unwrap_or_default();
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut operations = Vec::new();
    for entry in all(root, "Ntry") {
        let unreferenced = reference(entry).is_none();
        for mut operation in entry_operations(account, entry) {
            // Without a bank reference, two identical payments look the same: number the
            // later ones. The first keeps the identifier of earlier versions.
            if unreferenced {
                let count = seen.entry(operation.id.clone()).or_default();
                if *count > 0 {
                    operation.id = identifier(&[&operation.id, &count.to_string()]);
                }
                *count += 1;
            }
            operations.push(operation);
        }
    }
    operations
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATEMENT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<Document xmlns="urn:iso:std:iso:20022:tech:xsd:camt.053.001.08"><BkToCstmrStmt><Stmt>
<Acct><Id><IBAN>CH9300762011623852957</IBAN></Id></Acct>
<Ntry><Amt Ccy="CHF">80.00</Amt><CdtDbtInd>CRDT</CdtDbtInd><Sts><Cd>BOOK</Cd></Sts>
<BookgDt><Dt>2026-03-04</Dt></BookgDt><AcctSvcrRef>A1</AcctSvcrRef><NtryDtls>
<TxDtls><Amt Ccy="CHF">30.00</Amt><RltdPties><Dbtr><Pty><Nm>Anne</Nm></Pty></Dbtr></RltdPties></TxDtls>
<TxDtls><Amt Ccy="CHF">50.00</Amt><RltdPties><Dbtr><Nm>Bruno</Nm></Dbtr></RltdPties>
<RmtInf><Ustrd>Fee 2026</Ustrd></RmtInf></TxDtls></NtryDtls></Ntry>
<Ntry><Amt Ccy="CHF">12.50</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>
<BookgDt><Dt>2026-03-05</Dt></BookgDt><AddtlNtryInf>Bank fees</AddtlNtryInf></Ntry>
<Ntry><Amt Ccy="CHF">9.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>PDNG</Sts>
<BookgDt><Dt>2026-03-06</Dt></BookgDt></Ntry>
</Stmt></BkToCstmrStmt></Document>"#;

    #[test]
    fn a_statement_gives_its_booked_operations() {
        let found = read(STATEMENT);
        let shown: Vec<_> = found
            .iter()
            .map(|o| (o.label.as_str(), o.amount.to_f64()))
            .collect();
        assert_eq!(
            shown,
            [
                ("Anne", 30.0),
                ("Bruno Fee 2026", 50.0),
                ("Bank fees", -12.5)
            ]
        );
        assert_ne!(found[0].id, found[1].id);
        assert!(read("not xml").is_empty());
    }

    #[test]
    fn identical_payments_without_a_reference_are_all_kept() {
        let entry = r#"<Ntry><Amt Ccy="CHF">4.00</Amt><CdtDbtInd>DBIT</CdtDbtInd><Sts>BOOK</Sts>
<BookgDt><Dt>2026-03-05</Dt></BookgDt><AddtlNtryInf>Coffee</AddtlNtryInf></Ntry>"#;
        let once = read(&format!("<Document>{entry}</Document>"));
        let twice = read(&format!("<Document>{entry}{entry}</Document>"));
        assert_eq!(twice.len(), 2);
        assert_eq!(twice[0].id, once[0].id);
        assert_ne!(twice[0].id, twice[1].id);
    }
}
