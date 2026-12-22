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
    money::parse(text);
    model::parse_due(text);
    model::parse_percent(text);
});
