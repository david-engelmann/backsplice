use thiserror::Error;

#[derive(Debug, Error)]
pub enum DwarfError {
    #[error("object parse error: {0}")]
    Object(#[from] object::Error),

    #[error("gimli DWARF error: {0}")]
    Gimli(#[from] gimli::Error),

    #[error("core error: {0}")]
    Core(#[from] backsplice_core::CoreError),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("evaluation incomplete: {0}")]
    Evaluation(String),
}

pub type DwarfResult<T> = Result<T, DwarfError>;
