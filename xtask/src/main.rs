//! Builds ytmcli and puts everything it needs into one folder.
//!
//! `cargo xtask build` does it with optimizations, `cargo xtask build --debug` without.

use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const LOADER: &str = include_str!("loader.js");

fn main() -> Result<()> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let release = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["build"] => true,
        ["build", "--debug"] => false,
        _ => bail!("usage: cargo xtask build [--debug]"),
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().context("xtask is inside the workspace")?;
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let profile = target.join(if release { "release" } else { "debug" });

    let page = build_page(root, &target)?;
    let mut build = cargo(root);
    build.args(["build", "--package", "ytmcli", "--package", "ytmcli-engine"]).env("YTMCLI_PAGE_DIR", &page);
    if release {
        build.arg("--release");
    }
    run(&mut build)?;

    let output = target.join("ytmcli");
    fs::create_dir_all(&output)?;
    package_engine(&output, &profile)?;
    // Replacing a program in place would crash a running copy.
    let program = output.join("ytmcli");
    let _ = fs::remove_file(&program);
    fs::copy(profile.join("ytmcli"), &program)?;
    println!("Built {}", program.display());
    Ok(())
}

fn cargo(root: &Path) -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root);
    command
}

fn run(command: &mut Command) -> Result<()> {
    let status = command.status().with_context(|| format!("cannot run {command:?}"))?;
    ensure!(status.success(), "{command:?} failed");
    Ok(())
}

/// Compiles the page module to WebAssembly. Always optimized, because it is
/// sent into the page as text.
fn build_page(root: &Path, target: &Path) -> Result<PathBuf> {
    const TARGET: &str = "wasm32-unknown-unknown";
    run(cargo(root).args(["build", "--package", "ytmcli-page", "--release", "--target", TARGET]))
        .with_context(|| format!("if the target is missing, run `rustup target add {TARGET}`"))?;
    let output = target.join("page");
    fs::create_dir_all(&output)?;
    let mut bindings = wasm_bindgen_cli_support::Bindgen::new()
        .input_path(target.join(TARGET).join("release/ytmcli_page.wasm"))
        .no_modules(true)?
        .typescript(false)
        .generate_output()?;
    let script = format!("(() => {{\n{}\n{LOADER}}})();\n", bindings.js());
    // Unchanged files keep their time stamps, so Cargo does not rebuild the engine.
    write_if_changed(&output.join("page.js"), script.as_bytes())?;
    write_if_changed(&output.join("page.wasm"), &bindings.wasm_mut().emit_wasm())?;
    Ok(output)
}

fn write_if_changed(path: &Path, contents: &[u8]) -> Result<()> {
    if fs::read(path).ok().as_deref() != Some(contents) {
        fs::write(path, contents)?;
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn package_engine(output: &Path, profile: &Path) -> Result<()> {
    use cef::build_util::mac::{BundleInfo, bundle};
    const NAME: &str = "ytmcli-engine";
    let version = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
    let info = BundleInfo::new(NAME, "ytmcli.engine", "ytmcli", "en", version);
    let app = output.join(format!("{NAME}.app"));
    if app.exists() {
        fs::remove_dir_all(&app)?;
    }
    let app = bundle(output, profile, NAME, "ytmcli-engine-helper", None, info)?;
    // Without this, a Dock icon would appear whenever the engine starts.
    let path = app.join("Contents/Info.plist");
    let mut properties: plist::Dictionary = plist::from_file(&path)?;
    properties.insert("LSUIElement".into(), true.into());
    plist::to_file_xml(&path, &properties)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn package_engine(output: &Path, profile: &Path) -> Result<()> {
    let engine = output.join("engine");
    if engine.exists() {
        fs::remove_dir_all(&engine)?;
    }
    cef::build_util::linux::bundle(&engine, profile, "ytmcli-engine")?;
    // Chromium comes with more than 2 GB of debugging information.
    run(Command::new("strip").arg("--strip-unneeded").arg(engine.join("libcef.so")))?;
    for leftover in ["CMakeLists.txt", "archive.json"] {
        fs::remove_file(engine.join(leftover))?;
    }
    Ok(())
}
