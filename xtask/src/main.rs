//! Builds ytmcli and puts everything it needs into one folder.
//!
//! `cargo xtask build` does it with optimizations, `cargo xtask build --debug` without.
//! `cargo xtask package` also makes the archive that a release offers for this
//! kind of computer. `cargo xtask version minor` prepares the next one.

mod version;

use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

const LOADER: &str = include_str!("loader.js");

fn main() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().context("xtask is inside the workspace")?;
    let arguments: Vec<String> = env::args().skip(1).collect();
    let (release, archive) = match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["build"] => (true, false),
        ["build", "--debug"] => (false, false),
        ["package"] => (true, true),
        ["version", wanted] => return version::set(root, wanted),
        _ => bail!("usage: cargo xtask build [--debug] | package | version <major|minor|patch|1.2.3>"),
    };
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let profile = target.join(if release { "release" } else { "debug" });

    let page = build_page(root, &target)?;
    let mut build = cargo(root);
    build.args(["build", "--package", "ytmcli", "--package", "ytmcli-engine"]).env("YTMCLI_PAGE_DIR", &page);
    if release {
        build.arg("--release");
    }
    if let Some(source) = source(root) {
        build.env("YTMCLI_BUILD", source);
    }
    run(&mut build)?;

    // From scratch, so that nothing old is left in it. Replacing a program in
    // place would also crash a running copy.
    let output = target.join("ytmcli");
    if output.exists() {
        fs::remove_dir_all(&output)?;
    }
    fs::create_dir_all(&output)?;
    package_engine(&output, &profile)?;
    let program = output.join("ytm");
    fs::copy(profile.join("ytm"), &program)?;
    println!("Built {}", program.display());
    if archive { package(root, &target, &output) } else { Ok(()) }
}

/// Packs the folder. The names are the ones that `install.sh` and the updater ask for.
fn package(root: &Path, target: &Path, folder: &Path) -> Result<()> {
    let processor = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => bail!("there are no releases for {other} processors"),
    };
    fs::copy(root.join("LICENSE"), folder.join("LICENSE"))?;
    // Chromium's licenses have to come with it.
    let chromium = cef::sys::get_cef_dir().context("Chromium is missing")?;
    fs::copy(chromium.join("CREDITS.html"), folder.join("CHROMIUM-LICENSES.html"))?;
    let archive = target.join(format!("ytmcli-{}-{processor}.tar.gz", env::consts::OS));
    let mut pack = Command::new("tar");
    // Without this, macOS adds a hidden file for every other one.
    pack.env("COPYFILE_DISABLE", "1");
    run(pack.arg("-czf").arg(&archive).arg("-C").arg(target).arg("ytmcli"))?;
    println!("Packed {}", archive.display());
    Ok(())
}

/// Which commit this is, for `ytm --version`. Unknown without Git.
fn source(root: &Path) -> Option<String> {
    let git = |arguments: &[&str]| {
        let output = Command::new("git").current_dir(root).args(arguments).output().ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let commit = git(&["log", "-1", "--format=%h, %cs"])?;
    let is_changed = !git(&["status", "--porcelain"])?.is_empty();
    Some(if is_changed { format!("{commit}, with changes") } else { commit })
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
    cef::build_util::linux::bundle(&engine, profile, "ytmcli-engine")?;
    // Chromium comes with more than 2 GB of debugging information.
    run(Command::new("strip").arg("--strip-unneeded").arg(engine.join("libcef.so")))?;
    for leftover in ["CMakeLists.txt", "archive.json"] {
        fs::remove_file(engine.join(leftover))?;
    }
    Ok(())
}
