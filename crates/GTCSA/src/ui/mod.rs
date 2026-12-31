//! Shared Chongqing wayfinding UI layer for GTCSA v0.2.19.
//!
//! Organizes the presentation boundary into three small, pure modules:
//! - [`theme`]: color contract, spacing scale, type sizes, and contrast checks.
//! - [`bindings`]: single source of contextual action/key prompt strings.
//! - [`presentation`]: foreground modal ownership and toast priority rules.

pub mod bindings;
pub mod presentation;
pub mod theme;
