/// Why a Local AI step failed. Messages are shown to the user and never contain a token.
#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("not a HuggingFace repo: {0}")]
    InvalidRepo(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected response: {0}")]
    Parse(String),
    #[error("disk error: {0}")]
    Io(String),
    #[error("Local AI is not available on {0}")]
    UnsupportedPlatform(String),
    #[error("{0} did not match its checksum; the download was discarded")]
    ChecksumMismatch(String),
    #[error("cancelled")]
    Cancelled,
    #[error("unsafe archive: {0}")]
    UnsafeArchive(String),
    #[error("{0} is in use by a session")]
    ModelInUse(String),
}

impl LocalError {
    pub(crate) fn io(context: &str, err: std::io::Error) -> Self {
        Self::Io(format!("{context}: {err}"))
    }
}
