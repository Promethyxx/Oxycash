// oxycash-rs - push/rates.rs
use slint::{Global, ModelRc, SharedString, VecModel};

use crate::i18n::tr;
use crate::model::fmt;
use crate::money::Money;
use crate::rates::{Cache, METALS, PERIODS, iso_code};
use crate::state::AppState;
use crate::{AppWindow, RateChange, RateChoice, RateRow, Rates};

/// Offered next to the metals. Any other code can be typed.
const CURRENCIES: [&str; 4] = ["USD", "EUR", "GBP", "CHF"];

/// Without trailing zeros, up to the precision of the smallest unit of a metal.
fn quantity(amount: f64) -> String {
    let text = format!("{amount:.6}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub fn push_rates(window: &AppWindow, state: &AppState) {
    let cfg = &state.storage.cfg;
    let lang = &cfg.lang;
    let global = Rates::get(window);
    let base = iso_code(&cfg.currency);
    let cache = base.as_deref().map(Cache::load);
    let metal = |code: &str| {
        METALS
            .iter()
            .find(|(metal, _)| *metal == code)
            .map(|&(_, key)| tr(lang, key))
    };
    let mut total = Money::ZERO;
    let mut latest = None;
    let rows: Vec<RateRow> = state
        .storage
        .data
        .holdings
        .iter()
        .enumerate()
        .map(|(idx, holding)| {
            let price = cache.as_ref().and_then(|c| c.price(&holding.asset));
            let value = price.map(|(_, price)| Money::from(holding.amount * price));
            total += value.unwrap_or_default();
            latest = latest.max(price.and_then(|(day, _)| day));
            let changes: Vec<RateChange> = PERIODS
                .iter()
                .map(|&months| {
                    let change = cache
                        .as_ref()
                        .and_then(|c| c.change(&holding.asset, months));
                    RateChange {
                        text: change
                            .map_or_else(|| "—".into(), |v| format!("{v:+.1} %"))
                            .into(),
                        sign: change.map_or(0, |v| {
                            if v >= 0.05 {
                                1
                            } else if v <= -0.05 {
                                -1
                            } else {
                                0
                            }
                        }),
                    }
                })
                .collect();
            let name = match metal(&holding.asset) {
                Some(name) => {
                    format!("{name} ({} · {})", holding.asset, tr(lang, "rates_ounce"))
                }
                None => holding.asset.clone(),
            };
            RateRow {
                name: name.into(),
                amount: quantity(holding.amount).into(),
                price: price
                    .map_or_else(|| "—".into(), |(_, p)| format!("{p:.4} {}", cfg.currency))
                    .into(),
                value: value
                    .map_or_else(|| "—".into(), |v| format!("{} {}", fmt(v), cfg.currency))
                    .into(),
                changes: ModelRc::new(VecModel::from(changes)),
                idx: idx as i32,
            }
        })
        .collect();
    let choices = |codes: &[(&str, String)]| {
        let list: Vec<RateChoice> = codes
            .iter()
            .filter(|(code, _)| Some(*code) != base.as_deref())
            .map(|(code, name)| RateChoice {
                code: (*code).into(),
                name: name.into(),
            })
            .collect();
        ModelRc::new(VecModel::from(list))
    };
    let metals = METALS.map(|(code, key)| (code, tr(lang, key)));
    let currencies = CURRENCIES.map(|code| (code, code.to_string()));
    global.set_rows(ModelRc::new(VecModel::from(rows)));
    global.set_metals(choices(&metals));
    global.set_currencies(choices(&currencies));
    global.set_total(format!("{} {}", fmt(total), cfg.currency).into());
    global.set_day(
        latest
            .and_then(|day| day.parse::<jiff::civil::Date>().ok())
            .map_or_else(String::new, |day| day.strftime("%d.%m.%Y").to_string())
            .into(),
    );
    global.set_supported(base.is_some());
    global.set_labels(ModelRc::new(VecModel::from(
        ["rates_m1", "rates_m3", "rates_m6", "rates_y1"]
            .map(|key| SharedString::from(tr(lang, key)))
            .to_vec(),
    )));
}
