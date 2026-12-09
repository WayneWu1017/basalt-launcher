pub fn version() -> &'static str { env!("CARGO_PKG_VERSION") }

pub mod command;
pub mod keyfile;
pub mod settings;
