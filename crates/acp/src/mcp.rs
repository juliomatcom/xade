//! The `mcpServers` of `session/new`, `session/load` and `session/resume`.

use serde_json::{json, Value};
use xade_core::computer::SERVER_NAME;
use xade_core::ComputerMcpSpec;

/// Opt-in env var for testing Computer Use on ACP providers that are not yet live-verified.
pub const EXPERIMENTAL_ENV: &str = "XADE_EXPERIMENTAL_COMPUTER_USE";

/// True when `XADE_EXPERIMENTAL_COMPUTER_USE=1` is set in the environment.
pub fn experimental_computer_use() -> bool {
    std::env::var(EXPERIMENTAL_ENV).as_deref() == Ok("1")
}

/// Xade Code's `computer` server as a stdio entry, or none. ACP wants `env` as name/value pairs.
pub fn mcp_servers(computer_use: Option<&ComputerMcpSpec>) -> Value {
    let Some(spec) = computer_use else {
        return json!([]);
    };
    let env: Vec<Value> = spec
        .env
        .iter()
        .map(|(name, value)| json!({"name": name, "value": value}))
        .collect();
    json!([{
        "name": SERVER_NAME,
        "command": spec.command.to_string_lossy(),
        "args": spec.args,
        "env": env,
    }])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_has_the_stdio_shape() {
        assert_eq!(mcp_servers(None), json!([]));
        let spec = ComputerMcpSpec {
            command: "/apps/xade".into(),
            args: vec!["--mcp-computer".into()],
            env: vec![("XADE_COMPUTER_PORT".into(), "1".into())],
        };
        assert_eq!(
            mcp_servers(Some(&spec)),
            json!([{
                "name": "xade_computer",
                "command": "/apps/xade",
                "args": ["--mcp-computer"],
                "env": [{"name": "XADE_COMPUTER_PORT", "value": "1"}],
            }])
        );
    }
}
