//! `xade --mcp-computer`: the stdio MCP server a provider starts. It only forwards; the running
//! Xade Code does the work.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpStream};

use serde_json::{json, Value};

use crate::tool;

pub const FLAG: &str = "--mcp-computer";
pub(crate) const PORT_VAR: &str = "XADE_COMPUTER_PORT";
pub(crate) const TOKEN_VAR: &str = "XADE_COMPUTER_TOKEN";
pub(crate) const SESSION_VAR: &str = "XADE_COMPUTER_SESSION";

/// Serves stdin until it ends. Returns the process exit code.
pub fn run() -> i32 {
    let var = |name| std::env::var(name).unwrap_or_default();
    let port: Option<u16> = var(PORT_VAR).parse().ok();
    let mut link = Link {
        port,
        token: var(TOKEN_VAR),
        session: var(SESSION_VAR),
        open: None,
    };
    let stdin = std::io::stdin().lock();
    let mut stdout = std::io::stdout().lock();
    match serve(stdin, &mut stdout, &mut |arguments| link.call(arguments)) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

struct Link {
    port: Option<u16>,
    token: String,
    session: String,
    open: Option<(TcpStream, BufReader<TcpStream>)>,
}

impl Link {
    fn call(&mut self, arguments: &Value) -> Option<Value> {
        if self.open.is_none() {
            self.open = self.connect();
        }
        let (stream, reader) = self.open.as_mut()?;
        let result = exchange(stream, reader, &json!({"arguments": arguments}));
        if result.is_none() {
            // Never re-sent: the action may already have happened.
            self.open = None;
        }
        result
    }

    fn connect(&self) -> Option<(TcpStream, BufReader<TcpStream>)> {
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port?)).ok()?;
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        let hello = json!({"auth": self.token, "session_id": self.session});
        let answer = exchange(&mut stream, &mut reader, &hello)?;
        (answer["ok"] == true).then_some((stream, reader))
    }
}

fn exchange(
    stream: &mut TcpStream,
    reader: &mut BufReader<TcpStream>,
    request: &Value,
) -> Option<Value> {
    let mut line = request.to_string();
    line.push('\n');
    stream.write_all(line.as_bytes()).ok()?;
    let mut answer = String::new();
    if reader.read_line(&mut answer).ok()? == 0 {
        return None;
    }
    serde_json::from_str(&answer).ok()
}

/// The MCP methods a tool server needs: `initialize`, `ping`, `tools/list`, `tools/call`.
fn serve(
    input: impl BufRead,
    output: &mut impl Write,
    call: &mut dyn FnMut(&Value) -> Option<Value>,
) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        // Notifications get no answer.
        let Some(id) = message.get("id").cloned() else {
            continue;
        };
        let params = &message["params"];
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": {"tools": {}},
                "serverInfo": {
                    "name": xade_core::computer::SERVER_NAME,
                    "version": env!("CARGO_PKG_VERSION"),
                },
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": [tool::definition()]})),
            "tools/call" if params["name"] == tool::NAME => Ok(call(&params["arguments"])
                .unwrap_or_else(|| {
                    json!({
                        "content": [{"type": "text", "text": "Xade Code is not reachable"}],
                        "isError": true,
                    })
                })),
            "tools/call" => Err((-32602, "unknown tool")),
            _ => Err((-32601, "method not found")),
        };
        let reply = match result {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
            Err((code, message)) => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": {"code": code, "message": message},
            }),
        };
        writeln!(output, "{reply}")?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_server_answers_requests_and_ignores_notifications() {
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05"}}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#,
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#,
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"computer","arguments":{"action":"observe"}}}"#,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"other","arguments":{}}}"#,
            r#"{"jsonrpc":"2.0","id":6,"method":"resources/list"}"#,
            "not json",
        ]
        .join("\n");
        let mut output = Vec::new();
        let mut calls = Vec::new();
        serve(input.as_bytes(), &mut output, &mut |arguments| {
            calls.push(arguments.clone());
            None
        })
        .unwrap();
        let replies: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let ids: Vec<_> = replies.iter().map(|r| r["id"].as_u64().unwrap()).collect();
        assert_eq!(ids, [1, 2, 3, 4, 5, 6]);
        assert_eq!(replies[0]["result"]["protocolVersion"], "2024-11-05");
        assert_eq!(replies[2]["result"]["tools"][0]["name"], "computer");
        assert_eq!(replies[3]["result"]["isError"], true);
        assert_eq!(replies[4]["error"]["code"], -32602);
        assert_eq!(replies[5]["error"]["code"], -32601);
        assert_eq!(calls, [json!({"action": "observe"})]);
    }
}
