use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid path: {0}")]
    InvalidPath(String),

    #[error("no active subscription profile")]
    NoActiveProfile,

    #[error("invalid subscription outbound: {0}")]
    InvalidOutbound(String),

    #[error("invalid configuration: {0}")]
    InvalidConfig(String),
}
