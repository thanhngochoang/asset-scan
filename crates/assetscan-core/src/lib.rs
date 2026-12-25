//! Platform-independent rules of the AssetScan inventory tool.
//!
//! Everything that needs Windows (registry, WMI, network adapters) stays
//! behind [`registry::Registry`] or arrives as plain data in [`model`], so the
//! rules can be tested on any machine.

pub mod changes;
pub mod compare;
pub mod config;
pub mod export;
pub mod hardware;
pub mod import;
pub mod legacy;
pub mod model;
pub mod oracle;
pub mod prefill;
pub mod publish;
pub mod registry;
pub mod software;
pub mod state;
pub mod text;
