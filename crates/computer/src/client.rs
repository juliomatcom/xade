//! One long-lived MCP client over the stdio of `cua-driver mcp`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::spawn::Invocation;
use crate::ComputerError;

const TIMEOUT: Duration = Duration::from_secs(30);

/// A tool's answer.
#[derive(Debug, Default)]
pub(crate) struct Reply {
    pub is_error: bool,
    pub text: String,
    pub structured: Value,
    /// The MCP image content, passed on as it is.
    pub image: Option<Value>,
}

impl Reply {
    fn from_result(result: &Value) -> Self {
        let content = result["content"].as_array().map_or(&[][..], Vec::as_slice);
        let text: Vec<&str> = content.iter().filter_map(|c| c["text"].as_str()).collect();
        Reply {
            is_error: result["isError"].as_bool().unwrap_or(false),
            text: text.join("\n"),
            structured: result["structuredContent"].clone(),
            image: content.iter().find(|c| c["type"] == "image").cloned(),
        }
    }
}

pub(crate) struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    replies: Receiver<Value>,
    next_id: u64,
    dead: bool,
}

impl Client {
    pub fn start(invocation: &Invocation) -> Result<Self, ComputerError> {
        let mut child = invocation
            .command()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| ComputerError::io("starting the driver client", e))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ComputerError::Driver("driver stdio unavailable".into()));
        };
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            // Lines are never logged: they hold screen contents and typed text.
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if let Ok(message) = serde_json::from_str::<Value>(&line) {
                    if message.get("id").is_some() && tx.send(message).is_err() {
                        break;
                    }
                }
            }
        });
        let mut client = Client {
            child,
            stdin: Some(stdin),
            replies,
            next_id: 0,
            dead: false,
        };
        let never = AtomicBool::new(false);
        client.request(
            "initialize",
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": {},
                "clientInfo": {"name": "xade", "version": env!("CARGO_PKG_VERSION")},
            }),
            &never,
        )?;
        client.write(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(client)
    }

    /// The driver process is gone or stopped answering: start another.
    pub fn is_dead(&self) -> bool {
        self.dead
    }

    fn write(&mut self, message: &Value) -> Result<(), ComputerError> {
        let sent = self.stdin.as_mut().map(|stdin| {
            let mut line = message.to_string();
            line.push('\n');
            stdin
                .write_all(line.as_bytes())
                .and_then(|()| stdin.flush())
        });
        if matches!(sent, Some(Ok(()))) {
            Ok(())
        } else {
            self.dead = true;
            Err(ComputerError::Driver("the driver stopped".into()))
        }
    }

    fn request(
        &mut self,
        method: &str,
        params: Value,
        cancel: &AtomicBool,
    ) -> Result<Value, ComputerError> {
        self.next_id += 1;
        let id = self.next_id;
        self.write(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match self.replies.recv_timeout(Duration::from_millis(50)) {
                Ok(message) if message["id"] == id => {
                    return match message.get("error") {
                        Some(e) => Err(ComputerError::Driver(
                            e["message"].as_str().unwrap_or("driver error").to_string(),
                        )),
                        None => Ok(message["result"].clone()),
                    };
                }
                // The late answer to a cancelled call.
                Ok(_) => {}
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.dead = true;
                    return Err(ComputerError::Driver("the driver stopped".into()));
                }
            }
            if cancel.load(Ordering::SeqCst) {
                let _ = self.write(&json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/cancelled",
                    "params": {"requestId": id},
                }));
                return Err(ComputerError::Cancelled);
            }
            if Instant::now() >= deadline {
                self.dead = true;
                return Err(ComputerError::Driver("the driver did not answer".into()));
            }
        }
    }

    pub fn call(
        &mut self,
        tool: &str,
        arguments: Value,
        cancel: &AtomicBool,
    ) -> Result<Reply, ComputerError> {
        let params = json!({"name": tool, "arguments": arguments});
        let result = self.request("tools/call", params, cancel)?;
        Ok(Reply::from_result(&result))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // End of input is how the client is asked to exit.
        self.stdin.take();
        let deadline = Instant::now() + Duration::from_secs(2);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() >= deadline {
                xade_core::proc::kill_group(self.child.id(), true);
                let _ = self.child.kill();
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.wait();
    }
}
