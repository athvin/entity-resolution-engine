use thiserror::Error;

#[derive(Error, Debug)]
pub(crate) enum PlannerError {
    #[error("[AE008] Planning error: {0}")]
    PlanningError(String),
}

pub(crate) type PlannerResult<T> = Result<T, PlannerError>;
