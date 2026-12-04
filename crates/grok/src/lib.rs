//! Grok Build CLI adapter over ACP (`grok agent --no-leader stdio`, JSON-RPC 2.0 on stdio):
//! `GrokProvider` implements `xade_core::AgentProvider`.

pub mod models;
pub mod process;
pub mod provider;
pub mod rpc;
pub mod translate;

pub use provider::GrokProvider;
pub use translate::Translator;
