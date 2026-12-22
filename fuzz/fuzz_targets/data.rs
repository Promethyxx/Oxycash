#![no_main]
#![allow(dead_code)]

#[path = "../../src/model/mod.rs"]
mod model;
#[path = "../../src/money.rs"]
mod money;
#[path = "../../src/rebates.rs"]
mod rebates;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    if let Ok(data) = model::AppData::from_json(text) {
        data.to_json();
    }
    model::debts_from_json(text);
    model::savings_from_json(text);
});
