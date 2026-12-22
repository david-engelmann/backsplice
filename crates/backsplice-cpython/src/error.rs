use thiserror::Error;

#[derive(Debug, Error)]
pub enum CPythonError {
    #[error("invalid _Py_DebugOffsets cookie (expected 'xdebugpy')")]
    InvalidDebugCookie,

    #[error("truncated _Py_DebugOffsets block: expected at least {expected} bytes, got {actual}")]
    TruncatedDebugOffsets { expected: usize, actual: usize },

    #[error("unsupported CPython version hex 0x{0:08x}")]
    UnsupportedVersion(u32),

    #[error("core memory error: {0}")]
    Core(#[from] backsplice_core::CoreError),

    #[error("invalid frame chain: {0}")]
    InvalidFrame(String),
}

pub type CPythonResult<T> = Result<T, CPythonError>;
