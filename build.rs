use std::error::Error;
use std::fmt::Write;
use std::path::{Path, PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let out = PathBuf::from(std::env::var("OUT_DIR")?);
    translations(&out)?;
    let debug = std::env::var("PROFILE").is_ok_and(|profile| profile == "debug");
    let config = slint_build::CompilerConfiguration::new()
        .with_debug_info(debug)
        .with_include_paths(vec![out]);
    slint_build::compile_with_config("ui/main.slint", config)?;
    windows_resources();
    Ok(())
}

/// One property of the `I18n` global and one setter for each English string.
fn translations(out: &Path) -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=i18n/en.toml");
    let english: toml::Table = toml::from_str(&std::fs::read_to_string("i18n/en.toml")?)?;
    let mut global = String::from("export global I18n {\n");
    let mut push = String::from(
        "pub fn push_i18n(window: &AppWindow, lang: &str) {\n\
         let tr = i18n::get_translations(lang);\n\
         let i = I18n::get(window);\n",
    );
    for key in english.keys() {
        writeln!(
            global,
            "    in-out property <string> {};",
            key.replace('_', "-")
        )?;
        writeln!(
            push,
            "if let Some(&v) = tr.get(\"{key}\") {{ i.set_{key}(v.into()); }}"
        )?;
    }
    global.push_str("}\n");
    push.push_str("}\n");
    std::fs::write(out.join("i18n.slint"), global)?;
    std::fs::write(out.join("translations.rs"), push)?;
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
