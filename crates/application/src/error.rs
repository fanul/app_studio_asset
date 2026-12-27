use crate::ports::PortError;
use domain::export::ExportError;
use domain::generation::GenerationError;
use domain::media::MediaError;
use domain::relations::RelationError;
use domain::stage::StageError;
use domain::validation::Issue;

/// Every failure a use case can report. `code` is stable for API clients and logs.
#[derive(thiserror::Error, Debug)]
pub enum AppError {
    #[error("{0} not found")]
    NotFound(String),
    #[error("the quality gate found blocking errors")]
    Validation(Vec<Issue>),
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Media(#[from] MediaError),
    #[error(transparent)]
    Relation(#[from] RelationError),
    #[error(transparent)]
    Generation(#[from] GenerationError),
    #[error(transparent)]
    Export(#[from] ExportError),
    #[error(transparent)]
    Stage(#[from] StageError),
    /// The language model service failed; the message is the service's own.
    #[error("{0}")]
    Provider(String),
    #[error(transparent)]
    Port(PortError),
}

impl From<PortError> for AppError {
    fn from(error: PortError) -> Self {
        match error {
            PortError::NotFound(what) => AppError::NotFound(what),
            PortError::Rejected(reason) => AppError::Invalid(reason),
            PortError::Provider(message) => AppError::Provider(message),
            other => AppError::Port(other),
        }
    }
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            AppError::NotFound(_) => "not_found",
            AppError::Validation(_) => "validation_failed",
            AppError::Invalid(_) => "invalid_request",
            AppError::Media(_) => "invalid_media",
            AppError::Relation(_) => "invalid_relation",
            AppError::Generation(_) => "invalid_generation",
            AppError::Export(_) => "invalid_package",
            AppError::Stage(_) => "invalid_stage",
            AppError::Provider(_) => "provider_failed",
            AppError::Port(_) => "storage_failure",
        }
    }
}

pub type AppResult<T> = Result<T, AppError>;
