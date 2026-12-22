use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid causal DAG: {0}")]
    InvalidDag(String),

    #[error("memory read out of bounds at 0x{addr:x} (len {len})")]
    MemoryOutOfBounds { addr: u64, len: usize },

    #[error("memory access error: {0}")]
    MemoryAccess(String),

    #[error("hex decode error: {0}")]
    HexDecode(#[from] hex::FromHexError),

    #[error("arrow error: {0}")]
    Arrow(#[from] arrow::error::ArrowError),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type CoreResult<T> = Result<T, CoreError>;
