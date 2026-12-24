//! Native Windows VPN daemon and service host library for UnityMesh VPN.

#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod config;
pub mod daemon;
pub mod hooks_win;
pub mod http_api;
pub mod logging;
pub mod net_watcher;
pub mod prober;
pub mod service;
pub mod shield;
pub mod win_acl;
pub mod win_job;
