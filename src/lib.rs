pub fn version() -> &'static str { env!("CARGO_PKG_VERSION") }

pub mod checks;
pub mod health;
pub mod command;
pub mod keyfile;
pub mod patch;
pub mod portcheck;
pub mod settings;
pub mod app;
pub mod tailscale;
pub mod vram;
pub mod process;
pub mod discover;
pub mod i18n;
pub mod logtail;
pub mod net;
pub mod news;
pub mod models;
pub mod modelopts;
pub mod download;
pub mod hashes;
pub mod update;
pub mod links;
