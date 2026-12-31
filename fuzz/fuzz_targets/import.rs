#![no_main]
#![allow(dead_code)]

#[path = "../../src/accounting"]
mod accounting {
    pub mod camt;
}
#[path = "../../src/files"]
mod files {
    pub mod import;
}
#[path = "../../src/model/mod.rs"]
mod model;
#[path = "../../src/money.rs"]
mod money;
#[path = "../../src/rebates.rs"]
mod rebates;

use accounting::camt;
use files::import;
use libfuzzer_sys::fuzz_target;

// The first byte picks the format, the rest is the file
fuzz_target!(|input: (u8, &[u8])| {
    let (format, bytes) = input;
    let name = ["a.csv", "a.ofx", "a.xml", "a.xlsx"][usize::from(format % 4)];
    let operations = match import::read(name, bytes) {
        Some(import::Statement::Operations(found)) => found,
        Some(import::Statement::Table(table)) => {
            import::signature(&table);
            import::operations(&table, &import::guess(&table))
        }
        None => return,
    };
    let mut data = model::AppData::new_empty();
    import::apply(&mut data, &operations, None, 1, 2026);
});
