// Modified for Nutriterm 1.0 from v0.6.1 on 2026-12-20.
//! Local data storage, food search and terminal interface for Nutriterm.
pub mod activities;
pub mod app;
pub mod backups;
mod barcode;
pub use barcode::{normalize_typed as normalize_barcode, readings as barcode_readings};
pub mod barcode_library;
pub mod config;
pub mod connection;
pub mod db;
pub mod desktop;
pub mod details;
pub mod food;
pub mod food_facts;
pub mod home_network;
pub mod import;
pub mod import_csv;
pub mod legal;
pub mod mcp;
pub mod numbers;
pub mod nutrition;
pub mod open_files;
pub mod packaged;
pub mod release_check;
pub mod search;
pub mod signed_release;
pub mod sync;
pub mod theme;
pub mod ui;
#[cfg(unix)]
pub mod user_install;
