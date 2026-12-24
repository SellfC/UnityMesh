//! Pure core domain library for UnityMesh VPN.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod atomic_io;
pub mod client_helpers;
pub mod domains;
pub mod error;
pub mod models;
pub mod scoring;
pub mod singbox;
pub mod theme_tokens;
pub mod uri;
pub mod xray;
