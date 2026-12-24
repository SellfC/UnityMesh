//! Native lightweight Direct2D/DirectWrite + Win32 desktop client for UnityMesh VPN.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod app;
pub mod daemon_client;
pub mod dialogs;
pub mod map;
pub mod renderer;
pub mod theme;
pub mod tray;
pub mod win_helpers;

pub const GUI_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DEFAULT_BASE_DIR: &str = r"C:\Users\Public\Documents\UnityMeshVPN";
pub const DEFAULT_API_BASE: &str = "http://127.0.0.1:10810";
pub const XRAY_METRICS_ADDR: &str = "127.0.0.1:10814";
