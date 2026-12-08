//! Computer Use: a pinned `cua-driver` behind one `computer` tool. The controller owns the
//! driver, the lease and the safety rules; providers reach it through `xade --mcp-computer`
//! (`bridge`) over a loopback connection (`server`). All of it blocks: never call it on a UI
//! frame.

mod bridge;
mod client;
mod controller;
mod daemon;
mod install;
mod manifest;
mod server;
mod spawn;
mod takeover;
mod tool;

pub use bridge::{run as run_bridge, FLAG as BRIDGE_FLAG};
pub use controller::{Activity, ComputerController, ControlMode, Host, Preflight, Settings};
pub use install::Driver;
pub use manifest::VERSION;
pub use spawn::Platform;

#[derive(Debug, thiserror::Error)]
pub enum ComputerError {
    #[error("{what}: {source}")]
    Io {
        what: &'static str,
        source: std::io::Error,
    },
    #[error("download failed: {0}")]
    Download(String),
    #[error("the downloaded driver does not match its checksum")]
    Checksum,
    #[error("unsafe archive: {0}")]
    UnsafeArchive(String),
    #[error("Computer Use is not available on {0}")]
    UnsupportedPlatform(String),
    #[error("the driver's code signature was refused: {0}")]
    Signature(String),
    #[error("{0}")]
    Driver(String),
    #[error("the driver is not installed")]
    NotInstalled,
    #[error("cancelled")]
    Cancelled,
}

impl ComputerError {
    pub(crate) fn io(what: &'static str, source: std::io::Error) -> Self {
        ComputerError::Io { what, source }
    }
}
