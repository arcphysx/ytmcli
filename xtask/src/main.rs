//! Builds ytmcli and puts everything it needs into one folder.
//!
//! `cargo xtask build` does it with optimizations, `cargo xtask build --debug` without.
//! `cargo xtask package` also makes the archive that a release offers for this
//! kind of computer. `cargo xtask version minor` prepares the next one, and
//! `cargo xtask publish` signs and publishes it with the key from `cargo xtask key`.

mod chromium;
mod signing;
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
        ["publish"] => return signing::publish(root),
        ["key"] => return signing::create_key(root),
        ["chromium"] => return chromium::update(root),
        _ => bail!(
            "usage: cargo xtask build [--debug] | package | version <major|minor|patch|1.2.3> | publish | key | chromium"
        ),
    };
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let profile = target.join(if release { "release" } else { "debug" });

    // Comes first, because Cargo runs parts of Chromium's build.
    let chromium = chromium::prepare(root)?;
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
    run(cargo(root).args(["run", "--quiet", "--package", "xtask-bundle", "--"]).arg(&output).arg(&profile))?;
    let program = output.join("ytm");
    fs::copy(profile.join("ytm"), &program)?;
    println!("Built {}", program.display());
    if archive { package(root, &target, &output, &chromium) } else { Ok(()) }
}

/// Packs the folder. The names are the ones that `install.sh` and the updater ask for.
fn package(root: &Path, target: &Path, folder: &Path, chromium: &Path) -> Result<()> {
    let processor = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => bail!("there are no releases for {other} processors"),
    };
    fs::copy(root.join("LICENSE"), folder.join("LICENSE"))?;
    // Chromium's licenses have to come with it.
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let is_plain = text.len().is_multiple_of(2) && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    is_plain
        .then(|| (0..text.len()).step_by(2).filter_map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect())
}
