//! Helpers shared by the tests.

use crate::store::{model_id, InstalledFile, InstalledModel, LocalModelStore};

/// Installs a one-file model by hand.
pub(crate) fn seed(
    store: &LocalModelStore,
    owner: &str,
    repo: &str,
    variant: &str,
) -> InstalledModel {
    let dir = store.model_dir(owner, repo, variant).unwrap();
    std::fs::create_dir_all(&dir).unwrap();
    let filename = format!("{repo}-{variant}.gguf");
    std::fs::write(dir.join(&filename), b"gguf").unwrap();
    let model = InstalledModel {
        id: model_id(owner, repo, variant),
        name: format!("{repo} ({variant})"),
        repo: format!("{owner}/{repo}"),
        quant: variant.to_string(),
        files: vec![InstalledFile {
            filename,
            size_bytes: 4,
            sha256: None,
        }],
        total_bytes: 4,
        context_length: 32768,
        installed_at: 1,
        dir,
    };
    store.write_manifest(&model).unwrap();
    model
}

#[cfg(unix)]
pub(crate) use fakes::{crashing_binary, fake_binary, flaky_binary, SLOTS};

#[cfg(unix)]
mod fakes {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// What a real `llama-server` answered to `GET /slots` while reading a 9.6k-token prompt.
    pub(crate) const SLOTS: &str = r#"[{"id":0,"n_ctx":32768,"speculative":false,"is_processing":true,"id_task":2,"n_prompt_tokens":9643,"n_prompt_tokens_processed":8192,"n_prompt_tokens_cache":0,"next_token":[{"has_next_token":false,"has_new_line":false,"n_remain":8192,"n_decoded":0}]}]"#;

    /// The test binary doubles as the fake `llama-server`: run with `--ignored`, this test
    /// answers `/health` on `$XADE_FAKE_PORT` (`503` for `$XADE_FAKE_LOAD_MS` first) until killed.
    #[test]
    #[ignore = "runs as the fake llama-server"]
    fn fake_llama_server() {
        use std::io::{Read, Write};
        let port: u16 = std::env::var("XADE_FAKE_PORT").unwrap().parse().unwrap();
        let load_ms: u64 = std::env::var("XADE_FAKE_LOAD_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let ready = Instant::now() + Duration::from_millis(load_ms);
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buf = [0u8; 512];
            let n = stream.read(&mut buf).unwrap_or(0);
            if buf[..n].starts_with(b"GET /slots") {
                // A slot reading a long prompt, as a real server reports it (captured).
                let body = SLOTS;
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
                continue;
            }
            let reply: &[u8] = if Instant::now() >= ready {
                b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}"
            } else {
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            };
            let _ = stream.write_all(reply);
        }
    }

    /// A `llama-server` stand-in in `dir/name/`: a link to the committed script (never write an
    /// executable at test time) plus the files it reads.
    fn fake(dir: &Path, name: &str, load_ms: u64, mode: &str) -> PathBuf {
        let home = dir.join(name);
        std::fs::create_dir_all(&home).unwrap();
        let exe = std::env::current_exe().unwrap();
        std::fs::write(home.join("exe"), exe.to_string_lossy().as_bytes()).unwrap();
        std::fs::write(home.join("load_ms"), load_ms.to_string()).unwrap();
        std::fs::write(home.join("mode"), mode).unwrap();
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_llama_server.sh");
        let link = home.join("llama-server");
        std::os::unix::fs::symlink(script, &link).unwrap();
        link
    }

    /// Takes `load_ms` to become healthy.
    pub(crate) fn fake_binary(dir: &Path, name: &str, load_ms: u64) -> PathBuf {
        fake(dir, name, load_ms, "")
    }

    /// Exits with code 3 and a line on stderr.
    pub(crate) fn crashing_binary(dir: &Path) -> PathBuf {
        fake(dir, "crash", 0, "crash")
    }

    /// Loses a port race the first time it runs, then behaves.
    pub(crate) fn flaky_binary(dir: &Path) -> PathBuf {
        fake(dir, "flaky", 0, "flaky")
    }
}
