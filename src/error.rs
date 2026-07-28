//! Stable library errors and CLI exit-code mapping.

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("the requested operation is not implemented")]
    NotImplemented,
    #[error(transparent)]
    Validation(#[from] crate::model::ValidationError),
    #[error(transparent)]
    Target(#[from] crate::target::TargetError),
    #[error(transparent)]
    Client(#[from] crate::api::ClientError),
}

pub type Result<T> = std::result::Result<T, Error>;
