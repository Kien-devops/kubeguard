use thiserror::Error;

/// Top-level typed error for KubeGuard.
#[derive(Debug, Error)]
pub enum KubeGuardError {
    #[error("Kubernetes client error: {0}")]
    Kube(#[from] kube::Error),

    #[error("Failed to infer Kubernetes config: {0}")]
    KubeConfig(#[from] kube::config::InferConfigError),

    #[error("Kubernetes API request timed out: {0}")]
    Timeout(String),

    #[error("Validation error: {0}")]
    Validation(String),

    #[error("Bad request: {0}")]
    BadRequest(String),

    #[error("HTTP server error: {0}")]
    Server(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_yaml::Error),
}

pub type Result<T> = std::result::Result<T, KubeGuardError>;
