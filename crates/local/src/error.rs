/// Why a Local AI step failed. Messages are shown to the user and never contain a token.
#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("not a HuggingFace repo: {0}")]
    InvalidRepo(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected response: {0}")]
    Parse(String),
}
