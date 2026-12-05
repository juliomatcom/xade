//! Local AI: hardware probe, curated catalog, HuggingFace GGUF resolver and fit calculator.
//! Pure core; downloads, the `llama-server` pool and the provider come in later phases.

pub mod catalog;
pub mod error;
pub mod fit;
pub mod hardware;
pub mod hf;

pub use error::LocalError;
