fn main() -> Result<(), slint_build::CompileError> {
    slint_build::compile("ui/main.slint")?;
    windows_resources();
    Ok(())
}

#[cfg(target_os = "windows")]
fn windows_resources() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rustc-link-arg-bins=/SUBSYSTEM:WINDOWS");
    println!("cargo:rustc-link-arg-bins=/ENTRY:mainCRTStartup");
    let icon = std::path::Path::new("assets/Oxycash_icon.ico");
    if icon.exists() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon(&icon.to_string_lossy());
        if let Err(e) = res.compile() {
            println!("cargo::error=Failed to compile Windows resources: {e}");
        }
    }
}

#[cfg(not(target_os = "windows"))]
fn windows_resources() {}
