//! Embeds the page module, which `cargo xtask` builds first and passes on.

use std::{env, fs, path::PathBuf};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "linux") {
        // The engine's Chromium library lies next to it.
        println!("cargo::rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
    println!("cargo::rerun-if-env-changed=YTMCLI_PAGE_DIR");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR"));
    let source = env::var_os("YTMCLI_PAGE_DIR").map(PathBuf::from);
    for name in ["page.js", "page.wasm"] {
        let contents = match &source {
            Some(directory) => {
                let path = directory.join(name);
                println!("cargo::rerun-if-changed={}", path.display());
                fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
            }
            // Lets `cargo check` and `cargo test` run on their own. The engine
            // refuses to start without the module.
            None => Vec::new(),
        };
        fs::write(out.join(name), contents).expect("OUT_DIR is writable");
    }
}
