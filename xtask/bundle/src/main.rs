//! Puts the engine and Chromium together, in the way that each system wants it.
//!
//! This is a program of its own because Cargo needs Chromium to compile it, and
//! `cargo xtask` has to check Chromium before anything uses it.

use anyhow::{Context, Result};
use std::{env, path::Path};

/// The arguments are the folder to fill and the one with the compiled programs.
fn main() -> Result<()> {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let [output, profile] = &arguments[..] else { anyhow::bail!("use `cargo xtask build` instead") };
    bundle(Path::new(output), Path::new(profile)).context("cannot put the engine together")
}

#[cfg(target_os = "macos")]
fn bundle(output: &Path, profile: &Path) -> Result<()> {
    use cef::build_util::mac::{BundleInfo, bundle};
    const NAME: &str = "ytmcli-engine";
    let version = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
    let info = BundleInfo::new(NAME, "ytmcli.engine", "ytmcli", "en", version);
    let app = bundle(output, profile, NAME, "ytmcli-engine-helper", None, info)?;
    // Without this, a Dock icon would appear whenever the engine starts.
    let path = app.join("Contents/Info.plist");
    let mut properties: plist::Dictionary = plist::from_file(&path)?;
    properties.insert("LSUIElement".into(), true.into());
    plist::to_file_xml(&path, &properties)?;
    Ok(())
}

#[cfg(target_os = "linux")]
fn bundle(output: &Path, profile: &Path) -> Result<()> {
    let engine = output.join("engine");
    cef::build_util::linux::bundle(&engine, profile, "ytmcli-engine")?;
    // Chromium comes with more than 2 GB of debugging information.
    let strip = std::process::Command::new("strip").arg("--strip-unneeded").arg(engine.join("libcef.so")).status();
    anyhow::ensure!(strip.context("cannot run strip")?.success(), "strip failed");
    for leftover in ["CMakeLists.txt", "archive.json"] {
        std::fs::remove_file(engine.join(leftover))?;
    }
    Ok(())
}
