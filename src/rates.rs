// oxycash-rs - rates.rs
//! Daily rates of currencies and precious metals from Frankfurter, which needs no key.
//! Only currency codes are sent, never quantities.

use std::collections::BTreeMap;

use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::webdav::{limited_text, make_client};

const API: &str = "https://api.frankfurter.dev/v2/rates";
const CACHE_FILE: &str = "rates.json";

pub const METALS: [(&str, &str); 4] = [
    ("XAU", "rates_gold"),
    ("XAG", "rates_silver"),
    ("XPT", "rates_platinum"),
    ("XPD", "rates_palladium"),
];

/// The periods of the variations, in months.
pub const PERIODS: [i32; 4] = [1, 3, 6, 12];

/// The units of an asset bought by one unit of the base, by day written `YYYY-MM-DD`.
pub type Series = BTreeMap<String, f64>;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Cache {
    pub base: String,
    /// The day each series was downloaded
    pub fetched: BTreeMap<String, String>,
    pub series: BTreeMap<String, Series>,
}

#[derive(Deserialize)]
struct Quote {
    date: String,
    rate: f64,
}

/// The ISO code of the currency of the settings, which may be a symbol.
pub fn iso_code(currency: &str) -> Option<String> {
    let code = match currency.trim() {
        "$" => "USD",
        "€" => "EUR",
        "£" => "GBP",
        "¥" => "JPY",
        other => other,
    };
    (code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic()))
        .then(|| code.to_ascii_uppercase())
}

impl Cache {
    /// The cache for `base`, empty when the file holds another one.
    pub fn load(base: &str) -> Self {
        std::fs::read_to_string(crate::config::app_dir().join(CACHE_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
            .filter(|cache| cache.base == base)
            .unwrap_or_else(|| Self {
                base: base.to_string(),
                ..Self::default()
            })
    }

    pub fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(crate::config::app_dir().join(CACHE_FILE), text).map_err(|e| e.to_string())
    }

    pub fn is_stale(&self, asset: &str, today: Date) -> bool {
        asset != self.base && self.fetched.get(asset) != Some(&today.to_string())
    }

    /// The value of one unit of `asset` in the base, with its day.
    pub fn price(&self, asset: &str) -> Option<(Option<&str>, f64)> {
        if asset == self.base {
            return Some((None, 1.0));
        }
        let (day, rate) = self.series.get(asset)?.last_key_value()?;
        Some((Some(day.as_str()), 1.0 / rate))
    }

    /// The change in percent of the price of `asset` over the last `months`.
    pub fn change(&self, asset: &str, months: i32) -> Option<f64> {
        if asset == self.base {
            return Some(0.0);
        }
        let series = self.series.get(asset)?;
        let (last, now) = series.last_key_value()?;
        let from = last
            .parse::<Date>()
            .ok()?
            .checked_sub(months.months())
            .ok()?;
        let (_, then) = series.range(..=from.to_string()).next_back()?;
        Some((then / now - 1.0) * 100.0)
    }
}

/// A year of rates, and a few days more to find the value one year back.
fn url(base: &str, asset: &str, today: Date) -> Result<String, String> {
    let from = today
        .checked_sub(1.year().days(10))
        .map_err(|e| e.to_string())?;
    Ok(format!("{API}?base={base}&quotes={asset}&from={from}"))
}

fn parse(text: &str) -> Result<Series, String> {
    let quotes: Vec<Quote> = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let series: Series = quotes
        .into_iter()
        .filter(|q| q.rate.is_finite() && q.rate > 0.0)
        .map(|q| (q.date, q.rate))
        .collect();
    if series.is_empty() {
        return Err("no rate".to_string());
    }
    Ok(series)
}

pub fn fetch(base: &str, asset: &str, today: Date) -> Result<Series, String> {
    let response = make_client()?
        .get(url(base, asset, today)?)
        .send()
        .and_then(reqwest::blocking::Response::error_for_status)
        .map_err(|e| e.to_string())?;
    parse(&limited_text(response)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn gold() -> Result<Cache, String> {
        let text = r#"[
            {"date":"2025-12-20","base":"CHF","quote":"XAU","rate":0.0005},
            {"date":"2026-11-20","base":"CHF","quote":"XAU","rate":0.0004},
            {"date":"2026-12-22","base":"CHF","quote":"XAU","rate":0.00025}
        ]"#;
        let mut cache = Cache {
            base: "CHF".into(),
            ..Cache::default()
        };
        cache.series.insert("XAU".into(), parse(text)?);
        Ok(cache)
    }

    #[test]
    fn the_price_is_the_latest_one_in_the_base() -> Result<(), String> {
        let cache = gold()?;
        assert_eq!(cache.price("XAU"), Some((Some("2026-12-22"), 4000.0)));
        assert_eq!(cache.price("CHF"), Some((None, 1.0)));
        assert_eq!(cache.price("XAG"), None);
        Ok(())
    }

    #[test]
    fn a_change_compares_with_the_last_day_before_the_period() -> Result<(), String> {
        let cache = gold()?;
        let round = |months| cache.change("XAU", months).map(f64::round);
        assert_eq!(round(1), Some(60.0));
        assert_eq!(round(12), Some(100.0));
        assert_eq!(cache.change("XAU", 24), None);
        Ok(())
    }

    #[test]
    fn the_currency_of_the_settings_becomes_a_code() {
        assert_eq!(iso_code("€").as_deref(), Some("EUR"));
        assert_eq!(iso_code(" chf ").as_deref(), Some("CHF"));
        assert_eq!(iso_code("Fr."), None);
        assert_eq!(iso_code("a&b"), None);
    }

    #[test]
    fn a_year_and_a_few_days_are_asked_for() -> Result<(), String> {
        assert_eq!(
            url("CHF", "XAU", date(2026, 12, 22))?,
            "https://api.frankfurter.dev/v2/rates?base=CHF&quotes=XAU&from=2025-12-12"
        );
        Ok(())
    }

    #[test]
    fn an_empty_or_broken_answer_is_refused() {
        assert!(parse("[]").is_err());
        assert!(parse("{\"message\":\"not found\"}").is_err());
    }
}
