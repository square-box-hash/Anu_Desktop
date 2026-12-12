//! Core logic for Anu Desktop.
//!
//! Strictly decoupled from UI rendering (`anu-ui`) and GPU graph rendering
//! (`anu-graph`). All network IO, keychain access, routing, memory, and
//! storage operations live here.

pub mod config;
pub mod harness;
pub mod mcp;
pub mod memory;
pub mod providers;
pub mod router;
pub mod search;
pub mod skills;
pub mod store;
