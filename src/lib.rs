pub mod config;
pub mod i18n;
pub mod iconimg;
pub mod mdns_adv;
pub mod netinfo;
pub mod pairing;
pub mod platform;
pub mod sanitize;
pub mod server;
pub mod session;
pub mod state;
pub mod util;
pub mod web;
pub mod zipstream;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
