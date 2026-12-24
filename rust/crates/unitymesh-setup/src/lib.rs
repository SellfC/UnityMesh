//! Native Windows installer, uninstaller, and incremental GitHub updater for UnityMesh VPN.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod acl;
pub mod cleanup;
pub mod cli;
pub mod gui;
pub mod progress;
pub mod service;
pub mod shortcuts;
pub mod updater;

pub const DEFAULT_BASE_DIR: &str = r"C:\Users\Public\Documents\UnityMeshVPN";
pub const DEFAULT_GH_REPO: &str = "SellfC/UnityMesh";
pub const SERVICE_NAME: &str = "UnityMeshVPN";
pub const NRPT_COMMENT: &str = "UnityMeshDiscord";
pub const SETUP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Writes a line to stdout without panicking if the caller closed a redirected pipe
/// (e.g. during silent self-update after stopping `UnityMeshVPN.exe`).
#[macro_export]
macro_rules! safe_println {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, $($arg)*);
        let _ = out.flush();
    }};
}

/// Writes formatted text to stdout without panicking on broken pipe.
#[macro_export]
macro_rules! safe_print {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let mut out = std::io::stdout().lock();
        let _ = write!(out, $($arg)*);
        let _ = out.flush();
    }};
}

/// Writes a line to stderr without panicking on broken pipe.
#[macro_export]
macro_rules! safe_eprintln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let mut err = std::io::stderr().lock();
        let _ = writeln!(err, $($arg)*);
        let _ = err.flush();
    }};
}
