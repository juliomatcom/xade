//! HuggingFace repos as installable GGUF variants: repo input parsing, the file tree classifier
//! and the live fetch.

use std::io::Read;
use std::time::Duration;

use serde::Deserialize;

use crate::LocalError;

const HF_HOST: &str = "huggingface.co";
const TREE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_TREE_BYTES: u64 = 8 * 1024 * 1024;

/// Files that are not a chat model: vision projectors, adapters, draft models, importance data.
const NON_MODEL: [&str; 5] = ["mmproj", "lora", "dspark", "draft", "imatrix"];

/// Quant name prefixes that mark a tuned build: `UD-Q4_K_M` (Unsloth), `AD-Q4_K_M` (AtomicChat).
const TUNED_PREFIXES: [&str; 2] = ["UD", "AD"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GgufFile {
    /// Path in the repo, e.g. `BF16/Model-BF16-00001-of-00002.gguf`.
    pub path: String,
    pub size_bytes: u64,
    /// The LFS object id, which is the file's SHA-256.
    pub sha256: Option<String>,
    pub url: String,
}

/// One installable build of a model: a single file, or all shards of a split one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GgufVariant {
    /// The quant as written, tuned prefix included (`UD-Q4_K_M`), so `UD-Q4_K_M` and `Q4_K_M`
    /// can sit in one repo.
    pub id: String,
    /// The quant without its prefix (`Q4_K_M`); what ranking goes by.
    pub quant: String,
    /// Shards in order; `llama-server` loads the first.
    pub files: Vec<GgufFile>,
    pub total_bytes: u64,
}

/// `owner/repo` or `https://huggingface.co/owner/repo[/...]`, as `(owner, repo)`.
pub fn parse_repo_input(input: &str) -> Result<(String, String), LocalError> {
    let bad = || LocalError::InvalidRepo(input.trim().to_string());
    let text = input.trim();
    let path = match text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
    {
        Some(rest) => {
            let (host, path) = rest.split_once('/').ok_or_else(bad)?;
            if host != HF_HOST && host != "www.huggingface.co" {
                return Err(bad());
            }
            path
        }
        None => text,
    };
    let path = path.split(['?', '#']).next().unwrap_or("");
    let mut parts = path.split('/').filter(|p| !p.is_empty());
    let (Some(owner), Some(repo)) = (parts.next(), parts.next()) else {
        return Err(bad());
    };
    // A bare slug is exactly two segments; a URL may carry `/tree/main`, `/blob/...` and so on.
    if text.starts_with("http") || parts.next().is_none() {
        let valid = |s: &str| {
            s != "."
                && s != ".."
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        };
        if valid(owner) && valid(repo) && !matches!(owner, "datasets" | "spaces") {
            return Ok((owner.to_string(), repo.to_string()));
        }
    }
    Err(bad())
}

#[derive(Debug, Deserialize)]
struct TreeEntry {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    size: u64,
    lfs: Option<Lfs>,
}

#[derive(Debug, Deserialize)]
struct Lfs {
    oid: Option<String>,
    size: Option<u64>,
}

/// The installable variants in a repo's file tree (`/api/models/<repo>/tree/main?recursive=true`),
/// best-fit first is the caller's job. Non-model GGUFs are dropped, split shards are grouped and
/// an incomplete shard set is discarded.
pub fn parse_tree(owner: &str, repo: &str, json: &str) -> Result<Vec<GgufVariant>, LocalError> {
    let entries: Vec<TreeEntry> =
        serde_json::from_str(json).map_err(|e| LocalError::Parse(e.to_string()))?;
    let mut singles: Vec<(String, GgufFile)> = Vec::new();
    // (directory, base name, shard total) -> shards by index
    let mut sets: Vec<ShardSet> = Vec::new();
    for entry in entries.iter().filter(|e| e.kind == "file") {
        if !is_model_gguf(&entry.path) {
            continue;
        }
        let name = entry.path.rsplit('/').next().unwrap_or(&entry.path);
        let dir = &entry.path[..entry.path.len() - name.len()];
        let file = GgufFile {
            path: entry.path.clone(),
            size_bytes: entry
                .lfs
                .as_ref()
                .and_then(|l| l.size)
                .unwrap_or(entry.size),
            sha256: entry.lfs.as_ref().and_then(|l| l.oid.clone()),
            url: resolve_url(owner, repo, &entry.path),
        };
        match parse_shard(name) {
            Some((base, index, total)) => {
                match sets
                    .iter_mut()
                    .find(|s| s.dir == dir && s.base == base && s.total == total)
                {
                    Some(set) => set.shards.push((index, file)),
                    None => sets.push(ShardSet {
                        dir: dir.to_string(),
                        base: base.to_string(),
                        total,
                        shards: vec![(index, file)],
                    }),
                }
            }
            None => {
                let stem = name.get(..name.len() - ".gguf".len()).unwrap_or(name);
                singles.push((stem.to_string(), file));
            }
        }
    }
    let mut variants: Vec<GgufVariant> = Vec::new();
    let mut add = |stem: &str, files: Vec<GgufFile>| {
        let Some((id, quant)) = extract_quant(stem) else {
            tracing::debug!(stem, "gguf without a recognizable quant skipped");
            return;
        };
        if variants.iter().any(|v| v.id == id) {
            return;
        }
        let total_bytes = files.iter().map(|f| f.size_bytes).sum();
        variants.push(GgufVariant {
            id,
            quant,
            files,
            total_bytes,
        });
    };
    for (stem, file) in singles {
        add(&stem, vec![file]);
    }
    for mut set in sets {
        set.shards.sort_by_key(|(i, _)| *i);
        let complete = set.shards.len() as u32 == set.total
            && set
                .shards
                .iter()
                .enumerate()
                .all(|(n, (i, _))| *i == n as u32 + 1);
        if complete {
            add(&set.base, set.shards.into_iter().map(|(_, f)| f).collect());
        } else {
            tracing::debug!(base = %set.base, "incomplete shard set skipped");
        }
    }
    Ok(variants)
}

struct ShardSet {
    dir: String,
    base: String,
    total: u32,
    shards: Vec<(u32, GgufFile)>,
}

/// Whether a path is a `.gguf` chat model, not a projector, adapter or draft.
fn is_model_gguf(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".gguf") && !NON_MODEL.iter().any(|w| lower.contains(w))
}

/// `Name-Q4_K_M-00001-of-00002.gguf` as `("Name-Q4_K_M", 1, 2)`.
fn parse_shard(name: &str) -> Option<(&str, u32, u32)> {
    let stem = name.get(..name.len().checked_sub(".gguf".len())?)?;
    let (rest, total) = stem.rsplit_once('-')?;
    let (rest, of) = rest.rsplit_once('-')?;
    let (base, index) = rest.rsplit_once('-')?;
    let digits = |s: &str| s.len() == 5 && s.bytes().all(|b| b.is_ascii_digit());
    if of != "of" || !digits(index) || !digits(total) {
        return None;
    }
    Some((base, index.parse().ok()?, total.parse().ok()?))
}

/// A quant token: `Q4_K_M`, `IQ4_XS`, `Q8_0`, `BF16`, `F16`, `F32`, `MXFP4`.
fn is_quant(token: &str) -> bool {
    let t = token.to_ascii_uppercase();
    if matches!(t.as_str(), "BF16" | "F16" | "F32" | "MXFP4") {
        return true;
    }
    let Some(rest) = t.strip_prefix("IQ").or_else(|| t.strip_prefix('Q')) else {
        return false;
    };
    let mut parts = rest.split('_');
    let digits = parts.next().unwrap_or("");
    !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
        && parts.all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// The variant id and bare quant in a file stem: `Model-UD-Q4_K_M` is `("UD-Q4_K_M", "Q4_K_M")`.
fn extract_quant(stem: &str) -> Option<(String, String)> {
    let tokens: Vec<&str> = stem.split(['-', '.']).collect();
    let at = tokens.iter().rposition(|t| is_quant(t))?;
    let quant = tokens[at].to_ascii_uppercase();
    let prefix = at
        .checked_sub(1)
        .map(|i| tokens[i].to_ascii_uppercase())
        .filter(|p| TUNED_PREFIXES.contains(&p.as_str()));
    let id = match prefix {
        Some(p) => format!("{p}-{quant}"),
        None => quant.clone(),
    };
    Some((id, quant))
}

/// The quant of a variant id without its tuned prefix.
pub fn bare_quant(id: &str) -> &str {
    id.split_once('-')
        .filter(|(prefix, _)| TUNED_PREFIXES.contains(prefix))
        .map_or(id, |(_, quant)| quant)
}

/// Where a repo file downloads from.
pub fn resolve_url(owner: &str, repo: &str, path: &str) -> String {
    let mut encoded = String::with_capacity(path.len());
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            encoded.push(b as char);
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("https://{HF_HOST}/{owner}/{repo}/resolve/main/{encoded}")
}

fn tree_url(owner: &str, repo: &str) -> String {
    format!("https://{HF_HOST}/api/models/{owner}/{repo}/tree/main?recursive=true")
}

/// Whether the bearer token may be sent to `url`: only to huggingface.co itself over https.
pub(crate) fn may_send_token(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .is_some_and(|host| host == HF_HOST)
}

/// A repo's GGUF variants, live. Blocking: call it off the UI thread. The token (for gated
/// repos) goes only to huggingface.co, is never forwarded across a redirect and never logged.
pub fn fetch_repo_variants(
    owner: &str,
    repo: &str,
    hf_token: Option<&str>,
) -> Result<Vec<GgufVariant>, LocalError> {
    let url = tree_url(owner, repo);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TREE_TIMEOUT))
        .max_redirects(3)
        .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
        .user_agent("Xade")
        .build()
        .into();
    let mut request = agent.get(&url).header("Accept", "application/json");
    if let Some(token) = hf_token.filter(|t| !t.is_empty() && may_send_token(&url)) {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    let mut response = request.call().map_err(|e| match e {
        ureq::Error::StatusCode(401 | 403) => LocalError::Network(
            "access denied; this repo may be gated (set HF_TOKEN) or private".into(),
        ),
        ureq::Error::StatusCode(404) => LocalError::Network("repo not found".into()),
        other => LocalError::Network(other.to_string()),
    })?;
    let mut body = String::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_TREE_BYTES + 1)
        .read_to_string(&mut body)
        .map_err(|e| LocalError::Network(e.to_string()))?;
    if body.len() as u64 > MAX_TREE_BYTES {
        return Err(LocalError::Parse("file list too large".into()));
    }
    parse_tree(owner, repo, &body)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn ok(input: &str) -> (String, String) {
        parse_repo_input(input).unwrap()
    }

    #[test]
    fn repo_input_accepts_slugs_and_urls() {
        let want = ("unsloth".to_string(), "Inkling-2-Mini-GGUF".to_string());
        assert_eq!(ok("unsloth/Inkling-2-Mini-GGUF"), want);
        assert_eq!(ok("  unsloth/Inkling-2-Mini-GGUF/ "), want);
        assert_eq!(
            ok("https://huggingface.co/unsloth/Inkling-2-Mini-GGUF"),
            want
        );
        assert_eq!(
            ok("https://huggingface.co/unsloth/Inkling-2-Mini-GGUF/tree/main?x=1#y"),
            want
        );
        assert_eq!(
            ok("http://www.huggingface.co/unsloth/Inkling-2-Mini-GGUF/"),
            want
        );
    }

    #[test]
    fn repo_input_rejects_everything_else() {
        for bad in [
            "",
            "unsloth",
            "a/b/c",
            "../x",
            "a/..",
            "https://example.com/unsloth/Inkling-2-Mini-GGUF",
            "https://huggingface.co.evil.com/a/b",
            "https://huggingface.co/",
            "https://huggingface.co/datasets/a/b",
            "owner/re po",
            "owner/repo:Q4_K_M",
        ] {
            assert!(
                matches!(parse_repo_input(bad), Err(LocalError::InvalidRepo(_))),
                "{bad}"
            );
        }
    }

    fn file(path: &str, size: u64) -> String {
        format!(
            r#"{{"type":"file","path":"{path}","size":{size},"lfs":{{"oid":"{:0>64}","size":{size}}}}}"#,
            path.len()
        )
    }

    fn tree(files: &[(&str, u64)]) -> String {
        let entries: Vec<String> = files.iter().map(|(p, s)| file(p, *s)).collect();
        format!(
            r#"[{{"type":"directory","path":"dspark"}},{}]"#,
            entries.join(",")
        )
    }

    #[test]
    fn quants_keep_their_tuned_prefix_and_rank_on_the_bare_name() {
        for (stem, id, quant) in [
            ("Inkling-2-Mini-UD-Q4_K_M", "UD-Q4_K_M", "Q4_K_M"),
            ("Qwen4-35B-A3B-Uncensored-AD-Q4_K_M", "AD-Q4_K_M", "Q4_K_M"),
            ("Qwen3-8B-Q4_K_M", "Q4_K_M", "Q4_K_M"),
            ("GLM-4-32B-0414-UD-Q6_K_XL", "UD-Q6_K_XL", "Q6_K_XL"),
            ("Qwen3-Coder-30B-A3B-Instruct-IQ4_XS", "IQ4_XS", "IQ4_XS"),
            ("Qwen3-14B-BF16", "BF16", "BF16"),
            ("llama-2-7b.q4_k_m", "Q4_K_M", "Q4_K_M"),
            ("Qwen3-8B-Q8_0", "Q8_0", "Q8_0"),
        ] {
            assert_eq!(
                extract_quant(stem),
                Some((id.to_string(), quant.to_string())),
                "{stem}"
            );
            assert_eq!(bare_quant(id), quant);
        }
        assert_eq!(extract_quant("Qwen3-8B"), None);
        assert_eq!(extract_quant("Qwen4-35B"), None);
        assert_eq!(bare_quant("Q4_K_M"), "Q4_K_M");
    }

    #[test]
    fn inkling_drops_projectors_and_draft_models() {
        let json = tree(&[
            ("Inkling-2-Mini-UD-IQ4_XS.gguf", 15_733_756_512),
            ("Inkling-2-Mini-UD-Q4_K_M.gguf", 16_610_544_608),
            ("dspark-Inkling-2-Mini-Q8_0.gguf", 503_889_952),
            ("dspark-Inkling-2-Mini-Q8_0_Old.gguf", 402_278_560),
            ("dspark/dspark-Inkling-2-Mini-BF16.gguf", 647_792_800),
            ("mmproj-BF16.gguf", 641_805_760),
            ("mmproj-F16.gguf", 639_348_160),
            ("mmproj-F32.gguf", 1_273_048_512),
            ("README.md", 10),
        ]);
        let variants = parse_tree("unsloth", "Inkling-2-Mini-GGUF", &json).unwrap();
        let ids: Vec<_> = variants.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["UD-IQ4_XS", "UD-Q4_K_M"]);
        let q4 = &variants[1];
        assert_eq!(q4.quant, "Q4_K_M");
        assert_eq!(q4.total_bytes, 16_610_544_608);
        assert_eq!(q4.files.len(), 1);
        assert_eq!(
            q4.files[0].url,
            "https://huggingface.co/unsloth/Inkling-2-Mini-GGUF/resolve/main/Inkling-2-Mini-UD-Q4_K_M.gguf"
        );
        assert_eq!(q4.files[0].sha256.as_deref().map(str::len), Some(64));
    }

    #[test]
    fn qwen4_groups_shards_and_keeps_tuned_and_plain_builds_apart() {
        let json = tree(&[
            ("Qwen4-35B-A3B-Uncensored-AD-IQ4_XS.gguf", 35_430_220_064),
            ("Qwen4-35B-A3B-Uncensored-AD-Q4_K_M.gguf", 38_576_714_016),
            // Listed out of order on purpose.
            (
                "Qwen4-35B-A3B-Uncensored-AD-Q6_K-00002-of-00002.gguf",
                9_350_910_976,
            ),
            (
                "Qwen4-35B-A3B-Uncensored-AD-Q6_K-00001-of-00002.gguf",
                44_791_266_816,
            ),
            (
                "Qwen4-35B-A3B-Uncensored-Q8_0-00001-of-00002.gguf",
                44_911_526_656,
            ),
            (
                "Qwen4-35B-A3B-Uncensored-Q8_0-00002-of-00002.gguf",
                15_081_705_184,
            ),
            ("Qwen4-35B-A3B-Uncensored-Q4_K_M.gguf", 38_000_000_000),
            ("mmproj-Qwen4-35B-A3B-BF16.gguf", 902_822_048),
            ("mmproj-Qwen4-35B-A3B-F16.gguf", 899_283_104),
        ]);
        let variants = parse_tree("AtomicChat", "Qwen4-35B-A3B-Uncensored-GGUF", &json).unwrap();
        let mut ids: Vec<_> = variants.iter().map(|v| v.id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["AD-IQ4_XS", "AD-Q4_K_M", "AD-Q6_K", "Q4_K_M", "Q8_0"]);
        let q6 = variants.iter().find(|v| v.id == "AD-Q6_K").unwrap();
        assert_eq!(q6.files.len(), 2);
        assert!(q6.files[0].path.ends_with("-00001-of-00002.gguf"));
        assert!(q6.files[1].path.ends_with("-00002-of-00002.gguf"));
        assert_eq!(q6.total_bytes, 44_791_266_816 + 9_350_910_976);
        assert_eq!(q6.quant, "Q6_K");
    }

    #[test]
    fn incomplete_or_malformed_shard_sets_are_discarded() {
        let json = tree(&[
            ("M-Q4_K_M-00001-of-00003.gguf", 1),
            ("M-Q4_K_M-00003-of-00003.gguf", 1),
            ("M-Q5_K_M-00002-of-00002.gguf", 1),
            ("M-Q6_K-00001-of-00002.gguf", 1),
            ("M-Q6_K-00002-of-00002.gguf", 1),
        ]);
        let variants = parse_tree("o", "r", &json).unwrap();
        let ids: Vec<_> = variants.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, ["Q6_K"]);
    }

    #[test]
    fn shards_in_subfolders_group_per_folder_and_urls_are_encoded() {
        let json = tree(&[
            (
                "BF16/GLM-4-32B-0414-BF16-00001-of-00002.gguf",
                49_471_115_232,
            ),
            (
                "BF16/GLM-4-32B-0414-BF16-00002-of-00002.gguf",
                15_673_401_664,
            ),
            ("GLM-4-32B-0414-Q4_K_M.gguf", 19_680_022_848),
        ]);
        let variants = parse_tree("unsloth", "GLM-4-32B-0414-GGUF", &json).unwrap();
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[1].id, "BF16");
        assert_eq!(variants[1].files.len(), 2);
        assert_eq!(
            resolve_url("o", "r", "a b/c+d.gguf"),
            "https://huggingface.co/o/r/resolve/main/a%20b/c%2Bd.gguf"
        );
    }

    #[test]
    fn a_tree_that_is_not_a_list_is_a_parse_error() {
        assert!(matches!(
            parse_tree("o", "r", r#"{"error":"x"}"#),
            Err(LocalError::Parse(_))
        ));
        assert_eq!(parse_tree("o", "r", "[]").unwrap(), Vec::new());
    }

    #[test]
    fn the_token_only_goes_to_huggingface() {
        assert!(may_send_token(
            "https://huggingface.co/api/models/a/b/tree/main"
        ));
        assert!(!may_send_token("http://huggingface.co/api"));
        assert!(!may_send_token("https://cdn-lfs.huggingface.co/x"));
        assert!(!may_send_token("https://huggingface.co.evil.com/x"));
        assert!(!may_send_token("https://evil.com/huggingface.co"));
    }
}
