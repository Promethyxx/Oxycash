//! Invoices with the Swiss payment slip, following the implementation guidelines of the QR-bill.
use qrcode::{Color, EcLevel, QrCode};

use crate::accounting::pdf::{self, MM, Page};
use crate::error::Error;
use crate::model::Member;
use crate::money::Money;

pub struct Bill<'a> {
    pub iban: &'a str,
    pub creditor: &'a Member,
    pub debtor: &'a Member,
    pub amount: Money,
    pub currency: &'a str,
    /// Identifies the invoice in the reference of the payment
    pub invoice: &'a str,
    pub message: &'a str,
    pub date: &'a str,
    pub due: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Problem {
    Iban,
    Currency,
    Address,
    Amount,
}

pub fn compact(iban: &str) -> String {
    iban.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

/// The remainder by 97 of a text of digits and letters, a letter counting for two digits.
fn mod97(text: &str) -> Option<u32> {
    text.chars().try_fold(0, |rest, c| {
        let value = c.to_digit(36)?;
        let shift = if value > 9 { 100 } else { 10 };
        Some((rest * shift + value) % 97)
    })
}

fn valid_iban(iban: &str) -> bool {
    iban.len() == 21
        && iban.is_ascii()
        && (iban.starts_with("CH") || iban.starts_with("LI"))
        && mod97(&format!("{}{}", &iban[4..], &iban[..4])) == Some(1)
}

/// A QR-IBAN carries an institution number from 30000 to 31999.
fn is_qr_iban(iban: &str) -> bool {
    iban.get(4..9)
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (30_000..32_000).contains(&n))
}

/// The check digit of a QR reference, modulo 10 recursive.
fn mod10(digits: &str) -> u32 {
    const TABLE: [u32; 10] = [0, 9, 4, 6, 8, 2, 7, 1, 3, 5];
    let carry = digits
        .chars()
        .filter_map(|c| c.to_digit(10))
        .fold(0, |carry, d| TABLE[((carry + d) % 10) as usize]);
    (10 - carry) % 10
}

/// The reference type and the reference of an invoice, as the account asks for.
pub fn reference(iban: &str, invoice: &str) -> (&'static str, String) {
    let number = invoice.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    if is_qr_iban(iban) {
        let digits = format!("{number:026}");
        let check = mod10(&digits);
        ("QRR", format!("{digits}{check}"))
    } else {
        let body = format!("{number:016X}");
        let check = 98 - mod97(&format!("{body}RF00")).unwrap_or_default();
        ("SCOR", format!("RF{check:02}{body}"))
    }
}

fn clip(text: &str, length: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(length)
        .collect()
}

fn complete(m: &Member) -> bool {
    [&m.name, &m.zip, &m.city]
        .iter()
        .all(|field| !field.trim().is_empty())
        && m.country.len() == 2
}

fn address(m: &Member) -> [String; 7] {
    [
        "S".to_string(),
        clip(&m.name, 70),
        clip(&m.street, 70),
        clip(&m.number, 16),
        clip(&m.zip, 16),
        clip(&m.city, 35),
        m.country.clone(),
    ]
}

impl Bill<'_> {
    pub fn check(&self) -> Result<(), Problem> {
        if !valid_iban(&compact(self.iban)) {
            Err(Problem::Iban)
        } else if !["CHF", "EUR"].contains(&self.currency) {
            Err(Problem::Currency)
        } else if !complete(self.creditor) || !complete(self.debtor) {
            Err(Problem::Address)
        } else if self.amount <= Money::ZERO || self.amount.to_f64() > 999_999_999.99 {
            Err(Problem::Amount)
        } else {
            Ok(())
        }
    }

    /// The text the QR code holds.
    pub fn payload(&self) -> String {
        let iban = compact(self.iban);
        let (kind, reference) = reference(&iban, self.invoice);
        let mut lines = vec!["SPC".into(), "0200".into(), "1".into(), iban];
        lines.extend(address(self.creditor));
        // The ultimate creditor is reserved for later use
        lines.extend(std::iter::repeat_n(String::new(), 7));
        lines.push(format!("{:.2}", self.amount.to_f64()));
        lines.push(self.currency.to_string());
        lines.extend(address(self.debtor));
        lines.push(kind.to_string());
        lines.push(reference);
        lines.push(clip(self.message, 140));
        lines.push("EPD".into());
        lines.join("\r\n")
    }
}

/// Groups of characters separated by spaces, counted from the start or from the end.
fn grouped(text: &str, size: usize, from_end: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let first = if from_end { chars.len() % size } else { 0 };
    let mut out = String::new();
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && (i + size - first).is_multiple_of(size) {
            out.push(' ');
        }
        out.push(*c);
    }
    out
}

fn shown_amount(amount: Money) -> String {
    let text = format!("{:.2}", amount.to_f64());
    let (whole, cents) = text.split_once('.').unwrap_or((&text, "00"));
    format!("{}.{cents}", grouped(whole, 3, true))
}

struct Words {
    receipt: &'static str,
    part: &'static str,
    account: &'static str,
    reference: &'static str,
    information: &'static str,
    payer: &'static str,
    currency: &'static str,
    amount: &'static str,
    acceptance: &'static str,
    separate: &'static str,
    invoice: &'static str,
    due: &'static str,
}

/// The slip may only be written in these four languages.
fn words(lang: &str) -> Words {
    match lang {
        "fr" => Words {
            receipt: "Récépissé",
            part: "Section paiement",
            account: "Compte / Payable à",
            reference: "Référence",
            information: "Informations supplémentaires",
            payer: "Payable par",
            currency: "Monnaie",
            amount: "Montant",
            acceptance: "Point de dépôt",
            separate: "A détacher avant le versement",
            invoice: "Facture",
            due: "Échéance",
        },
        "de" => Words {
            receipt: "Empfangsschein",
            part: "Zahlteil",
            account: "Konto / Zahlbar an",
            reference: "Referenz",
            information: "Zusätzliche Informationen",
            payer: "Zahlbar durch",
            currency: "Währung",
            amount: "Betrag",
            acceptance: "Annahmestelle",
            separate: "Vor der Einzahlung abzutrennen",
            invoice: "Rechnung",
            due: "Fällig am",
        },
        "it" => Words {
            receipt: "Ricevuta",
            part: "Sezione pagamento",
            account: "Conto / Pagabile a",
            reference: "Riferimento",
            information: "Informazioni supplementari",
            payer: "Pagabile da",
            currency: "Valuta",
            amount: "Importo",
            acceptance: "Punto di accettazione",
            separate: "Da staccare prima del versamento",
            invoice: "Fattura",
            due: "Scadenza",
        },
        _ => Words {
            receipt: "Receipt",
            part: "Payment part",
            account: "Account / Payable to",
            reference: "Reference",
            information: "Additional information",
            payer: "Payable by",
            currency: "Currency",
            amount: "Amount",
            acceptance: "Acceptance point",
            separate: "Separate before paying in",
            invoice: "Invoice",
            due: "Due",
        },
    }
}

fn address_lines(m: &Member) -> [String; 3] {
    let zip = if m.country == "CH" || m.country == "LI" {
        m.zip.clone()
    } else {
        format!("{}-{}", m.country, m.zip)
    };
    [
        m.name.clone(),
        format!("{} {}", m.street, m.number).trim().to_string(),
        format!("{zip} {}", m.city),
    ]
}

/// A heading and its lines, written downwards. Returns where the next one starts.
fn block(page: &mut Page, x: f32, y: f32, sizes: (f32, f32), head: &str, lines: &[String]) -> f32 {
    let (small, large) = sizes;
    let mut y = y;
    page.text(x * MM, y * MM, small, true, head);
    for line in lines.iter().filter(|l| !l.is_empty()) {
        y -= large * 1.15 / MM;
        page.text(x * MM, y * MM, large, false, line);
    }
    y - large * 2.0 / MM
}

fn swiss_cross(page: &mut Page, x: f32, y: f32) {
    let mut square = |w: f32, h: f32, black: bool| {
        page.rect(
            (x - w / 2.0) * MM,
            (y - h / 2.0) * MM,
            w * MM,
            h * MM,
            black,
        );
    };
    square(7.4, 7.4, false);
    square(6.4, 6.4, true);
    square(3.9, 1.17, false);
    square(1.17, 3.9, false);
}

fn code(page: &mut Page, payload: &str) -> Result<(), Error> {
    let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M)
        .map_err(|e| Error::Message(e.to_string()))?;
    let (left, top, side) = (67.0, 88.0, 46.0);
    let modules = code.width();
    let step = side / modules as f32;
    for (i, color) in code.to_colors().into_iter().enumerate() {
        if color == Color::Dark {
            let x = left + (i % modules) as f32 * step;
            let y = top - (i / modules + 1) as f32 * step;
            page.rect(x * MM, y * MM, step * MM, step * MM, true);
        }
    }
    swiss_cross(page, left + side / 2.0, top - side / 2.0);
    Ok(())
}

pub fn document(bill: &Bill, lang: &str) -> Result<Vec<u8>, Error> {
    let words = words(lang);
    let iban = compact(bill.iban);
    let (kind, reference) = reference(&iban, bill.invoice);
    let reference = if kind == "QRR" {
        let (head, tail) = reference.split_at(2);
        format!("{head} {}", grouped(tail, 5, false))
    } else {
        grouped(&reference, 4, false)
    };
    let mut account = vec![grouped(&iban, 4, false)];
    account.extend(address_lines(bill.creditor));
    let payer = address_lines(bill.debtor);
    let amount = shown_amount(bill.amount);
    let currency = bill.currency.to_string();
    let mut page = Page::default();

    // The invoice itself, above the slip
    let mut y = block(
        &mut page,
        20.0,
        275.0,
        (11.0, 10.0),
        &bill.creditor.name,
        &{
            let [_, street, city] = address_lines(bill.creditor);
            [street, city]
        },
    );
    y = block(&mut page, 120.0, y, (11.0, 10.0), &payer[0], &payer[1..]);
    page.text(20.0 * MM, (y - 6.0) * MM, 14.0, true, &{
        format!("{} {}", words.invoice, bill.date)
    });
    page.text(20.0 * MM, (y - 16.0) * MM, 10.0, false, bill.message);
    page.right(190.0 * MM, (y - 16.0) * MM, 10.0, true, &{
        format!("{currency} {amount}")
    });
    page.line((20.0 * MM, (y - 19.0) * MM), (190.0 * MM, (y - 19.0) * MM));
    if !bill.due.is_empty() {
        let due = format!("{}: {}", words.due, bill.due);
        page.text(20.0 * MM, (y - 26.0) * MM, 10.0, false, &due);
    }

    page.text(5.0 * MM, 107.0 * MM, 7.0, false, words.separate);
    page.line((0.0, 105.0 * MM), (pdf::WIDTH, 105.0 * MM));
    page.line((62.0 * MM, 0.0), (62.0 * MM, 105.0 * MM));

    // Receipt
    page.text(5.0 * MM, 96.0 * MM, 11.0, true, words.receipt);
    let sizes = (6.0, 8.0);
    let y = block(&mut page, 5.0, 88.0, sizes, words.account, &account);
    let y = block(
        &mut page,
        5.0,
        y,
        sizes,
        words.reference,
        std::slice::from_ref(&reference),
    );
    block(&mut page, 5.0, y, sizes, words.payer, &payer);
    page.text(5.0 * MM, 33.0 * MM, 6.0, true, words.currency);
    page.text(20.0 * MM, 33.0 * MM, 6.0, true, words.amount);
    page.text(5.0 * MM, 29.0 * MM, 8.0, false, &currency);
    page.text(20.0 * MM, 29.0 * MM, 8.0, false, &amount);
    page.right(57.0 * MM, 20.0 * MM, 6.0, true, words.acceptance);

    // Payment part
    page.text(67.0 * MM, 96.0 * MM, 11.0, true, words.part);
    code(&mut page, &bill.payload())?;
    page.text(67.0 * MM, 33.0 * MM, 8.0, true, words.currency);
    page.text(87.0 * MM, 33.0 * MM, 8.0, true, words.amount);
    page.text(67.0 * MM, 28.0 * MM, 10.0, false, &currency);
    page.text(87.0 * MM, 28.0 * MM, 10.0, false, &amount);
    let sizes = (8.0, 10.0);
    let y = block(&mut page, 118.0, 97.0, sizes, words.account, &account);
    let y = block(&mut page, 118.0, y, sizes, words.reference, &[reference]);
    let message = [clip(bill.message, 50)];
    let y = block(&mut page, 118.0, y, sizes, words.information, &message);
    block(&mut page, 118.0, y, sizes, words.payer, &payer);

    pdf::document(vec![page], "")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(name: &str) -> Member {
        Member {
            name: name.into(),
            street: "Rue du Lac".into(),
            number: "1".into(),
            zip: "1000".into(),
            city: "Lausanne".into(),
            country: "CH".into(),
            ..Member::default()
        }
    }

    #[test]
    fn accounts_and_references_are_checked() {
        assert!(valid_iban("CH9300762011623852957"));
        assert!(!valid_iban("CH9400762011623852957"));
        assert!(is_qr_iban("CH4431999123000889012"));
        assert!(!is_qr_iban("CH9300762011623852957"));
        assert_eq!(mod10("21000000000313947143000901"), 7);
        let (kind, text) = reference("CH9300762011623852957", "d1");
        assert_eq!((kind, text.len()), ("SCOR", 20));
        assert_eq!(mod97(&format!("{}{}", &text[4..], &text[..4])), Some(1));
        let (kind, text) = reference("CH4431999123000889012", "d1");
        assert_eq!((kind, text.len()), ("QRR", 27));
    }

    #[test]
    fn a_bill_has_the_lines_of_the_guidelines() -> Result<(), Error> {
        let (creditor, debtor) = (member("Club"), member("Anne"));
        let bill = Bill {
            iban: "CH93 0076 2011 6238 5295 7",
            creditor: &creditor,
            debtor: &debtor,
            amount: 1949.75.into(),
            currency: "CHF",
            invoice: "d1",
            message: "Fee 2026",
            date: "2026-01-01",
            due: "2026-01-31",
        };
        assert_eq!(bill.check(), Ok(()));
        let payload = bill.payload();
        let lines: Vec<&str> = payload.split("\r\n").collect();
        assert_eq!(lines.len(), 31);
        assert_eq!(lines[3], "CH9300762011623852957");
        assert_eq!(lines[18], "1949.75");
        assert_eq!(lines[27], "SCOR");
        assert_eq!(lines[30], "EPD");
        assert_eq!(shown_amount(bill.amount), "1 949.75");
        assert!(document(&bill, "fr")?.starts_with(b"%PDF"));
        let unknown = Member::default();
        let bill = Bill {
            debtor: &unknown,
            ..bill
        };
        assert_eq!(bill.check(), Err(Problem::Address));
        Ok(())
    }
}
