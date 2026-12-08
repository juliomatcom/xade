//! The loopback side of the controller: newline-delimited JSON, authenticated by the first line
//! with the session's own token.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use serde_json::{json, Value};
use xade_core::SessionId;

use crate::controller::Shared;
use crate::ComputerError;

/// Longest line a bridge may send.
const MAX_LINE: u64 = 1 << 20;

pub(crate) struct Server {
    pub port: u16,
    stop: Arc<AtomicBool>,
}

impl Server {
    pub fn start(controller: Weak<Shared>) -> Result<Self, ComputerError> {
        let io = |e| ComputerError::io("listening on the loopback address", e);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(io)?;
        let port = listener.local_addr().map_err(io)?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let controller = controller.clone();
                std::thread::spawn(move || {
                    if let Err(e) = serve(stream, &controller) {
                        tracing::debug!(error = %e, "computer bridge connection ended");
                    }
                });
            }
        });
        Ok(Server { port, stop })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop.
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let _ = TcpStream::connect_timeout(&address, Duration::from_millis(200));
    }
}

fn read_json(reader: &mut BufReader<TcpStream>) -> std::io::Result<Option<Value>> {
    let mut line = String::new();
    if reader.by_ref().take(MAX_LINE).read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(serde_json::from_str(&line).ok())
}

fn write_json(stream: &mut TcpStream, value: &Value) -> std::io::Result<()> {
    let mut line = value.to_string();
    line.push('\n');
    stream.write_all(line.as_bytes())
}

fn serve(mut stream: TcpStream, controller: &Weak<Shared>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let Some(hello) = read_json(&mut reader)? else {
        return Ok(());
    };
    let session = hello["session_id"]
        .as_str()
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .map(SessionId);
    let token = hello["auth"].as_str().unwrap_or_default();
    let Some(session) = session else {
        return Ok(());
    };
    if !controller
        .upgrade()
        .is_some_and(|c| c.authorized(session, token))
    {
        return Ok(());
    }
    write_json(&mut stream, &json!({"ok": true}))?;
    // A bridge lives as long as its CLI, idle most of the time.
    stream.set_read_timeout(None)?;
    while let Some(request) = read_json(&mut reader)? {
        let Some(controller) = controller.upgrade() else {
            break;
        };
        // Checked again: the session may have closed since the connection opened.
        if !controller.authorized(session, token) {
            break;
        }
        let result = controller.call(session, &request["arguments"]);
        write_json(&mut stream, &result)?;
    }
    Ok(())
}
