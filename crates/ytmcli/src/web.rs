//! The few requests that this program makes itself. The engine does all others.

use std::{
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    sync::Once,
    time::Duration,
};

/// The two pages that people can open from here.
pub const PROJECT: &str = env!("CARGO_PKG_REPOSITORY");
pub const MUSIC: &str = "https://music.youtube.com";

/// Sends requests that take no longer than `limit`. Addresses on the internet
/// have to be encrypted; only a test server on this computer may do without.
pub fn agent(limit: Duration, server: &str) -> ureq::Agent {
    static CRYPTOGRAPHY: Once = Once::new();
    CRYPTOGRAPHY.call_once(|| {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    });
    ureq::Agent::config_builder()
        .https_only(!server.starts_with("http://127.0.0.1:"))
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(Some(limit))
        .user_agent(concat!("ytmcli/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// The server to use, which tests replace by their own.
pub fn server(variable: &str, usual: &str) -> String {
    std::env::var(variable).ok().filter(|server| !server.is_empty()).unwrap_or_else(|| usual.into())
}

/// Opens an address in the user's own browser. Returns whether that worked.
pub fn show(address: &str) -> bool {
    Command::new(if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" })
        .arg(address)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // The browser may belong to this program from now on, but not to this terminal.
        .process_group(0)
        .status()
        .is_ok_and(|status| status.success())
}
