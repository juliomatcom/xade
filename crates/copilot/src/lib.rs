//! GitHub Copilot CLI adapter over ACP (`copilot --acp`, JSON-RPC 2.0 on stdio):
//! `CopilotProvider` implements `xade_core::AgentProvider`.

pub mod models;
pub mod probe;
pub mod process;
pub mod provider;
pub mod translate;

pub use provider::CopilotProvider;
pub use translate::Translator;
