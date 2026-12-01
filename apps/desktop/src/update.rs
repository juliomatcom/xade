//! Background startup check for a newer GitHub release of Xade.

use std::io::Read;
use std::time::Duration;

/// Where the update badge and About dialog's Update button send the user.
pub const INSTALL_URL: &str = "https://xade.pro/#install";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const RELEASES_API: &str = "https://api.github.com/repos/juliomatcom/xade/releases/latest";
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: u32 = 5;
const MAX_BYTES: usize = 256 * 1024;

/// Parses `MAJOR.MINOR.PATCH`, ignoring a leading `v`/`V` and any `-pre` or `+build` suffix
/// (such as CI's `v0.10.0-build.97`).
pub fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let s = raw.trim();
    let s = s
        .strip_prefix('v')
        .or_else(|| s.strip_prefix('V'))
        .unwrap_or(s);
    let core = s.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Returns `Some("M.m.p")` when `tag` represents a strictly newer release than `current`.
pub fn newer_version(tag: &str, current: &str) -> Option<String> {
    let latest = parse_version(tag)?;
    let cur = parse_version(current)?;
    (latest > cur).then(|| format!("{}.{}.{}", latest.0, latest.1, latest.2))
}

/// Parses a GitHub `/releases/latest` JSON payload and returns the newer version if applicable.
pub fn extract_newer_version(body: &str, current: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let obj = value.as_object()?;
    if obj.get("draft").and_then(serde_json::Value::as_bool) == Some(true)
        || obj.get("prerelease").and_then(serde_json::Value::as_bool) == Some(true)
    {
        return None;
    }
    let tag = obj.get("tag_name").and_then(serde_json::Value::as_str)?;
    newer_version(tag, current)
}

/// Checks GitHub's latest release (blocking). Returns `Some("M.m.p")` only when a strictly newer
/// version is published; network or parse errors are logged at debug and ignored.
pub fn check_latest() -> Option<String> {
    check_url(RELEASES_API, CURRENT_VERSION)
}

fn check_url(url: &str, current: &str) -> Option<String> {
    match fetch_body(url) {
        Ok(body) => extract_newer_version(&body, current),
        Err(e) => {
            tracing::debug!(error = %e, "update check skipped");
            None
        }
    }
}

fn fetch_body(url: &str) -> Result<String, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(HTTP_TIMEOUT))
        .max_redirects(MAX_REDIRECTS)
        .user_agent(format!("Xade/{CURRENT_VERSION}"))
        .build()
        .into();
    let mut response = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_BYTES {
        return Err("release payload too large".into());
    }
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_plain_and_ci_build_tags() {
        assert_eq!(parse_version("0.10.0"), Some((0, 10, 0)));
        assert_eq!(parse_version("v0.10.0-build.97"), Some((0, 10, 0)));
        assert_eq!(parse_version("V1.2.3+meta"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        assert_eq!(parse_version("v1.2.x"), None);
    }

    #[test]
    fn compares_versions_strictly_newer() {
        assert_eq!(newer_version("v0.10.0-build.97", "0.10.0"), None);
        assert_eq!(newer_version("v0.9.9-build.99", "0.10.0"), None);
        assert_eq!(
            newer_version("v0.10.1-build.98", "0.10.0"),
            Some("0.10.1".into())
        );
        assert_eq!(
            newer_version("v0.11.0-build.100", "0.10.0"),
            Some("0.11.0".into())
        );
        assert_eq!(newer_version("v1.0.0", "0.10.0"), Some("1.0.0".into()));
    }

    #[test]
    fn ignores_draft_and_prerelease_payloads() {
        let draft = r#"{"tag_name":"v9.0.0","draft":true,"prerelease":false}"#;
        let pre = r#"{"tag_name":"v9.0.0","draft":false,"prerelease":true}"#;
        let real = r#"{"tag_name":"v0.11.0-build.105","draft":false,"prerelease":false}"#;
        assert_eq!(extract_newer_version(draft, "0.10.0"), None);
        assert_eq!(extract_newer_version(pre, "0.10.0"), None);
        assert_eq!(extract_newer_version(real, "0.10.0"), Some("0.11.0".into()));
    }

    #[test]
    fn check_url_reads_github_release_json_and_ignores_errors() {
        let serve = |status: &str, body: &'static str| {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/releases/latest", listener.local_addr().unwrap());
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            );
            std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut req = [0; 1024];
                let _ = stream.read(&mut req);
                let _ = stream
                    .write_all(head.as_bytes())
                    .and_then(|()| stream.write_all(body.as_bytes()));
            });
            url
        };

        let newer = serve("200 OK", r#"{"tag_name":"v0.11.0-build.101"}"#);
        assert_eq!(check_url(&newer, "0.10.0"), Some("0.11.0".into()));

        let same = serve("200 OK", r#"{"tag_name":"v0.10.0-build.97"}"#);
        assert_eq!(check_url(&same, "0.10.0"), None);

        let failing = serve("500 Internal Server Error", "oops");
        assert_eq!(check_url(&failing, "0.10.0"), None);
    }
}
