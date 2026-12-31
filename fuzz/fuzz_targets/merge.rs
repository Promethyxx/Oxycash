#![no_main]
#![allow(dead_code)]

#[path = "../../src/cloud"]
mod cloud {
    pub mod merge;
}

use cloud::merge;
use libfuzzer_sys::fuzz_target;
use serde_json::Value;

// Base, local and remote copies, one per line
fuzz_target!(|text: &str| {
    let mut copies = text.lines().map(serde_json::from_str::<Value>);
    let (Some(Ok(base)), Some(Ok(local)), Some(Ok(remote))) =
        (copies.next(), copies.next(), copies.next())
    else {
        return;
    };
    merge::merge(&base, &local, &remote);
    merge::split(&base, &local, &remote);
});
