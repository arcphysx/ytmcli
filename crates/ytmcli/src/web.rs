//! The few requests that ytmcli makes itself. The browser does all others.

use std::{sync::Once, time::Duration};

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
