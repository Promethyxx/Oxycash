#[cfg(not(target_os = "android"))]
fn main() -> Result<(), slint::PlatformError> {
    Oxycash_And::run_desktop()
}

#[cfg(target_os = "android")]
fn main() {}
