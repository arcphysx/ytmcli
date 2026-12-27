//! Runs inside the YouTube Music page: reads what the page shows and passes on
//! what the user asks for.
//!
//! It only acts on a request from the user, one at a time, through the same
//! navigation and player that the page itself uses. It never touches adverts.

mod levels;
mod parse;

#[cfg(target_arch = "wasm32")]
mod bridge;
#[cfg(target_arch = "wasm32")]
mod dom;
#[cfg(target_arch = "wasm32")]
mod meter;
#[cfg(target_arch = "wasm32")]
mod music;
