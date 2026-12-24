//! txtkit core library (headless, no GUI dependencies).

pub mod applog;
pub mod cli;
pub mod instance;
pub mod integration;
pub mod core;
pub mod paths;
pub mod platform;
#[cfg(feature = "gui")]
pub mod ui;
