use thiserror::Error;

#[derive(Debug, Error)]
pub enum RspError {
    #[error("invalid RSP packet: {0}")]
    InvalidPacket(String),

    #[error("RSP checksum mismatch: expected {expected:02x}, got {actual:02x}")]
    ChecksumMismatch { expected: u8, actual: u8 },

    #[error("watchpoint limit exceeded: attempted to arm {attempted} > max {max}")]
    WatchpointLimitExceeded { attempted: usize, max: usize },

    #[error("duplicate or invalid watchpoint: {0}")]
    InvalidWatchpoint(String),

    #[error("RSP transport error: {0}")]
    Transport(String),

    #[error("platform unsupported: {0}")]
    PlatformUnsupported(String),

    #[error("core error: {0}")]
    Core(#[from] backsplice_core::CoreError),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type RspResult<T> = Result<T, RspError>;
