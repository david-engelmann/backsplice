use thiserror::Error;

#[derive(Debug, Error)]
pub enum SliceError {
    #[error("core error: {0}")]
    Core(#[from] backsplice_core::CoreError),

    #[error("rsp error: {0}")]
    Rsp(#[from] backsplice_rsp::RspError),

    #[error("dwarf error: {0}")]
    Dwarf(#[from] backsplice_dwarf::DwarfError),

    #[error("cpython error: {0}")]
    CPython(#[from] backsplice_cpython::CPythonError),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("invalid query: {0}")]
    InvalidQuery(String),
}

pub type SliceResult<T> = Result<T, SliceError>;
