// oxycash-rs - rebates.rs
// Discounts lower the lines they name, refunds add an income line in the month they arrive.
use crate::model::{AppData, Line, MONTHS, Month, Rebate};
use crate::money::Money;

const SECTIONS: [&str; 4] = ["income", "withdrawals", "fixed", "variables"];

/// Sections holding the bills a rebate can apply to.
pub const BILLS: [&str; 3] = ["withdrawals", "fixed", "variables"];

impl Rebate {
    /// Every `freq` months from the start month to December, 12 meaning that month only.
    pub fn applies(&self, month: usize) -> bool {
        let Some(start) = MONTHS.iter().position(|&m| m == self.start) else {
            return false;
        };
        month >= start && (month - start).is_multiple_of(self.freq.clamp(1, 12) as usize)
    }

    fn on(&self, gross: Money) -> Money {
        let value = self.value.max(0.0);
        let off = Money::from(if self.percent {
            gross.to_f64() * value.min(100.0) / 100.0
        } else {
            value
        });
        off.min(gross).max(Money::ZERO)
    }

    fn targets(&self, line: &Line) -> bool {
        line.name == self.name && line.debt_id.is_none() && line.rebate_id.is_empty()
    }
}

impl Line {
    /// Bank and cash before any discount.
    pub fn gross(&self) -> (Money, Money) {
        (self.bank + self.off_bank, self.cash + self.off_cash)
    }

    fn discount(&mut self, off: Money) {
        let from_bank = off.min(self.bank.max(Money::ZERO));
        let from_cash = (off - from_bank).min(self.cash.max(Money::ZERO));
        self.bank -= from_bank;
        self.off_bank += from_bank;
        self.cash -= from_cash;
        self.off_cash += from_cash;
    }
}

fn apply_month(rules: &[Rebate], mi: usize, month: &mut Month) {
    for section in SECTIONS {
        for line in month.section_mut(section) {
            (line.bank, line.cash) = line.gross();
            (line.off_bank, line.off_cash) = (Money::ZERO, Money::ZERO);
        }
    }

    let active: Vec<&Rebate> = rules.iter().filter(|r| r.applies(mi)).collect();
    for rule in active.iter().filter(|r| !r.refund) {
        if !BILLS.contains(&rule.section.as_str()) {
            continue;
        }
        for line in month.section_mut(&rule.section) {
            if rule.targets(line) {
                let (bank, cash) = line.gross();
                line.discount(rule.on(bank + cash));
            }
        }
    }

    let refunds: Vec<(String, String, Money)> = active
        .iter()
        .filter(|r| r.refund && BILLS.contains(&r.section.as_str()))
        .filter_map(|rule| {
            let gross = month
                .section(&rule.section)
                .iter()
                .filter(|l| rule.targets(l))
                .map(|l| l.gross().0 + l.gross().1)
                .sum();
            let back = rule.on(gross);
            let id = format!("{}-{}", rule.id, MONTHS[mi]);
            (back > Money::ZERO).then(|| (id, format!("↩ {}", rule.name), back))
        })
        .collect();

    // A refund already received stays, as an ordinary line
    month.income.retain_mut(|line| {
        if line.rebate_id.is_empty() || refunds.iter().any(|(id, ..)| *id == line.rebate_id) {
            return true;
        }
        line.rebate_id.clear();
        !line.payments.is_empty()
    });
    for (id, name, back) in refunds {
        match month.income.iter_mut().find(|l| l.rebate_id == id) {
            Some(line) => (line.bank, line.cash) = (back, Money::ZERO),
            None => month.income.push(Line {
                id: id.clone(),
                rebate_id: id,
                bank: back,
                ..Line::new(name)
            }),
        }
    }
}

impl AppData {
    /// Recompute every discounted amount and refund. Safe to call repeatedly.
    pub fn apply_rebates(&mut self) {
        for (mi, key) in MONTHS.iter().enumerate() {
            if let Some(month) = self.months.get_mut(*key) {
                apply_month(&self.rebates, mi, month);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> AppData {
        let mut data = AppData::new_empty();
        for month in data.months.values_mut() {
            month.fixed.push(Line {
                bank: 650.0.into(),
                ..Line::new("Helsana")
            });
        }
        data
    }

    fn rule(refund: bool, freq: u32, start: &str) -> Rebate {
        Rebate {
            id: "r".into(),
            name: "Helsana".into(),
            section: "fixed".into(),
            refund,
            value: 10.0,
            percent: true,
            freq,
            start: start.into(),
        }
    }

    fn bank(data: &AppData, month: &str) -> f64 {
        data.months[month].fixed[0].bank.to_f64()
    }

    #[test]
    fn a_discount_lowers_the_scheduled_months_once() {
        let mut data = data();
        data.rebates.push(rule(false, 3, "FEB"));
        data.apply_rebates();
        data.apply_rebates();
        assert_eq!(bank(&data, "JAN"), 650.0);
        assert_eq!(bank(&data, "FEB"), 585.0);
        assert_eq!(bank(&data, "MAR"), 650.0);
        assert_eq!(bank(&data, "MAI"), 585.0);
        assert_eq!(
            data.months["FEB"].fixed[0].gross(),
            (650.0.into(), Money::ZERO)
        );

        data.rebates.clear();
        data.apply_rebates();
        assert_eq!(bank(&data, "FEB"), 650.0);
    }

    #[test]
    fn a_refund_adds_income_and_leaves_the_bill() {
        let mut data = data();
        data.rebates.push(rule(true, 12, "MAR"));
        data.apply_rebates();
        data.apply_rebates();
        assert_eq!(bank(&data, "MAR"), 650.0);
        assert_eq!(data.months["MAR"].income.len(), 1);
        assert_eq!(data.months["MAR"].income[0].bank, 65.0.into());
        assert!(data.months["APR"].income.is_empty());

        data.rebates.clear();
        data.apply_rebates();
        assert!(data.months["MAR"].income.is_empty());
    }
}
