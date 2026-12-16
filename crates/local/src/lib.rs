//! Local AI: hardware probe, curated catalog, HuggingFace GGUF resolver and fit calculator, the
//! on-disk store, resumable downloads and runtime installers, and the `llama-server` pool. The
//! `AgentProvider` that ties them to OpenCode comes in a later phase.

pub mod catalog;
pub mod download;
pub mod error;
mod extract;
pub mod fit;
pub mod hardware;
pub mod hf;
pub mod provider;
pub mod runtime_manifest;
pub mod server;
pub mod store;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod testing;

pub use download::{agent, install_archive, DownloadCancel};
pub use error::LocalError;
pub use provider::{LocalProvider, LocalStatus, DEFAULT_DISABLED_TOOLS};
pub use runtime_manifest::{ArchiveKind, AssetSpec};
pub use store::LocalModelStore;
