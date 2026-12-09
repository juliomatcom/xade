//! Turns file paths in message markdown into links that open the file in Xade's editor.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};

use egui_commonmark::CommonMarkCache;
use pulldown_cmark::utils::TextMergeWithOffset;
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use uuid::Uuid;

use super::markdown::markdown_with_find;
use crate::workspace::find::ChatFind;

/// Link destinations with this prefix are link hooks, never URLs.
const SCHEME: &str = "xade-file:";

struct Linked {
    text: String,
    /// `(link destination in markdown, resolved file path)` for every hooked file link.
    hooks: Vec<(String, PathBuf)>,
}

/// Linked markdown per message, so paths are checked on disk once, not every frame.
#[derive(Default)]
pub struct PathLinks {
    linked: HashMap<(Uuid, usize, usize), Linked>,
}

impl PathLinks {
    /// Renders `text` (message `id`) with existing file paths as links; returns a clicked path.
    pub fn markdown(
        &mut self,
        ui: &mut egui::Ui,
        cache: &mut CommonMarkCache,
        cwd: &Path,
        id: Uuid,
        text: &str,
        find: Option<&mut ChatFind>,
    ) -> Option<PathBuf> {
        self.markdown_block(ui, cache, cwd, (id, 0), text, find)
    }

    /// Like `markdown`, for one of the several blocks a message is drawn as; `block` tells them
    /// apart.
    pub fn markdown_block(
        &mut self,
        ui: &mut egui::Ui,
        cache: &mut CommonMarkCache,
        cwd: &Path,
        (id, block): (Uuid, usize),
        text: &str,
        find: Option<&mut ChatFind>,
    ) -> Option<PathBuf> {
        let key = (id, block, text.len());
        let linked = self.linked.entry(key).or_insert_with(|| {
            let (text, hooks) = linkify(text, cwd, |p| {
                crate::workspace::scope::may_read(p, cwd) && p.is_file()
            });
            Linked { text, hooks }
        });
        // The hooks live only while this block draws: every viewer walks all of the cache's
        // hooks, so hooks left behind made each block cost more the longer the chat.
        for (dest, _) in &linked.hooks {
            cache.add_link_hook(dest.clone());
        }
        markdown_with_find(ui, cache, (id, block), &linked.text, find);
        let mut clicked = None;
        for (dest, path) in &linked.hooks {
            if cache.remove_link_hook(dest) == Some(true) {
                clicked = Some(path.clone());
            }
        }
        clicked
    }
}

/// Rewrites plain-text and inline-code paths that `exists` accepts (resolved against `cwd`)
/// into links, and hooks existing markdown links (`file://` or local paths) that resolve to an
/// existing file so they open in Xade's editor instead of the system browser.
fn linkify(
    text: &str,
    cwd: &Path,
    exists: impl Fn(&Path) -> bool,
) -> (String, Vec<(String, PathBuf)>) {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut seen: HashMap<String, Option<PathBuf>> = HashMap::new();
    let mut resolve = |token: &str| -> Option<PathBuf> {
        seen.entry(token.to_string())
            .or_insert_with(|| {
                let path = candidate(token, cwd)?;
                exists(&path).then_some(path)
            })
            .clone()
    };
    // (source range, link text, destination, resolved file path when hooked)
    let mut edits: Vec<(Range<usize>, String, String, Option<PathBuf>)> = Vec::new();
    let mut hooks: Vec<(String, PathBuf)> = Vec::new();
    let mut push_hook = |dest: String, path: PathBuf| {
        if !hooks.iter().any(|(d, _)| d == &dest) {
            hooks.push((dest, path));
        }
    };
    let mut skip = 0usize;
    for (event, range) in TextMergeWithOffset::new(Parser::new_ext(text, opts).into_offset_iter()) {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) => {
                if skip == 0 {
                    if let Some(path) = link_dest_path(&dest_url, cwd).filter(|p| exists(p)) {
                        push_hook(dest_url.into_string(), path);
                    }
                }
                skip += 1;
            }
            Event::Start(Tag::CodeBlock(_) | Tag::Image { .. }) | Event::Start(Tag::HtmlBlock) => {
                skip += 1;
            }
            Event::End(TagEnd::CodeBlock | TagEnd::Link | TagEnd::Image | TagEnd::HtmlBlock) => {
                skip = skip.saturating_sub(1);
            }
            Event::Code(code) if skip == 0 => {
                let token = strip_line_suffix(code.trim());
                if token.contains(char::is_whitespace) {
                    continue;
                }
                if let Some(path) = resolve(token) {
                    let label = text[range.clone()].to_string();
                    let d = dest(&path);
                    edits.push((range, label, d, Some(path)));
                }
            }
            // Only text that is its own source, so byte offsets map 1:1.
            Event::Text(t) if skip == 0 && text.get(range.clone()) == Some(&*t) => {
                for (start, word) in words(&t) {
                    let (lead, core) = trim_punct(word);
                    if is_url(core) {
                        let at = range.start + start + lead;
                        edits.push((at..at + core.len(), escape(core), core.to_string(), None));
                        continue;
                    }
                    let token = strip_line_suffix(core);
                    if let Some(path) = resolve(token) {
                        let at = range.start + start + lead;
                        let d = dest(&path);
                        edits.push((at..at + token.len(), escape(token), d, Some(path)));
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (range, label, dest, path) in edits {
        if range.start < at {
            continue;
        }
        out.push_str(&text[at..range.start]);
        out.push_str(&format!("[{label}](<{dest}>)"));
        // Web links open in the browser by themselves; only file links are hooks.
        if let Some(path) = path {
            push_hook(dest, path);
        }
        at = range.end;
    }
    out.push_str(&text[at..]);
    (out, hooks)
}

/// Resolves an existing markdown link destination (`file://` URL or relative/absolute local path,
/// with optional `#L...` fragment or `:line` suffix) to a filesystem path. Returns `None` for
/// web URLs or any other scheme.
fn link_dest_path(dest_url: &str, cwd: &Path) -> Option<PathBuf> {
    let raw = dest_url.split('#').next().unwrap_or(dest_url).trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(rest) = raw
        .strip_prefix("file://localhost")
        .or_else(|| raw.strip_prefix("file://"))
    {
        let decoded = percent_decode(rest);
        let stripped = strip_line_suffix(&decoded);
        let path_str = match stripped.as_bytes() {
            // Windows file URL: `file:///C:/...` -> `C:/...`
            [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => &stripped[1..],
            _ => stripped,
        };
        return (!path_str.is_empty()).then(|| PathBuf::from(path_str));
    }
    if raw.contains("://") || raw.starts_with("mailto:") {
        return None;
    }
    let decoded = percent_decode(raw);
    let token = strip_line_suffix(&decoded);
    if token.is_empty() {
        return None;
    }
    if let Some(rest) = token.strip_prefix("~/") {
        return dirs::home_dir().map(|h| h.join(rest));
    }
    Some(cwd.join(token))
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// A bare web address; the viewer opens its link in the default browser.
fn is_url(token: &str) -> bool {
    (token.starts_with("https://") || token.starts_with("http://"))
        && token.len() > 8
        && !token.contains(['<', '>', '`'])
}

/// The path a token names, when it looks like one; never touches the disk.
fn candidate(token: &str, cwd: &Path) -> Option<PathBuf> {
    let looks_like_path = (token.contains('/') || token.contains('.'))
        && !token.contains("://")
        && !token
            .chars()
            .any(|c| matches!(c, '<' | '>' | '[' | ']' | '\\' | '&' | '`'))
        && token.chars().any(char::is_alphanumeric)
        && token.len() <= 1024;
    if !looks_like_path {
        return None;
    }
    if let Some(rest) = token.strip_prefix("~/") {
        return dirs::home_dir().map(|h| h.join(rest));
    }
    Some(cwd.join(token))
}

fn dest(path: &Path) -> String {
    format!("{SCHEME}{}", path.display())
}

/// Backslash-escapes markdown punctuation so link text renders as typed.
fn escape(token: &str) -> String {
    let mut s = String::with_capacity(token.len());
    for c in token.chars() {
        if matches!(c, '*' | '_' | '~' | '|') {
            s.push('\\');
        }
        s.push(c);
    }
    s
}

/// Whitespace-separated words with their byte offsets.
fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split(char::is_whitespace)
        .filter(|w| !w.is_empty())
        .map(move |w| (w.as_ptr() as usize - text.as_ptr() as usize, w))
}

/// Drops quotes, brackets and sentence punctuation around a word; returns the bytes cut in front.
fn trim_punct(word: &str) -> (usize, &str) {
    let lead = |c: char| matches!(c, '"' | '\'' | '(' | '[' | '{' | '<');
    let trail = |c: char| {
        matches!(
            c,
            '"' | '\'' | ')' | ']' | '}' | '>' | ',' | ';' | ':' | '.' | '!' | '?'
        )
    };
    let core = word.trim_start_matches(lead);
    let cut = word.len() - core.len();
    (cut, core.trim_end_matches(trail))
}

/// `src/a.rs:12` and `src/a.rs:12:4` name `src/a.rs`.
fn strip_line_suffix(token: &str) -> &str {
    let mut t = token;
    for _ in 0..2 {
        match t.rsplit_once(':') {
            Some((head, n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => t = head,
            _ => break,
        }
    }
    t
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn run(text: &str) -> (String, Vec<(String, PathBuf)>) {
        let files = [
            "/w/src/main.rs",
            "/w/Cargo.toml",
            "/abs/x.md",
            "/w/my_mod.rs",
            "/w/my file.md",
        ];
        linkify(text, Path::new("/w"), |p| {
            files.iter().any(|f| Path::new(f) == p)
        })
    }

    #[test]
    fn bare_web_addresses_become_links_without_file_hooks() {
        let (out, hooks) = run("Open (https://example.com/a?b=1), then src/main.rs.");
        assert_eq!(
            out,
            "Open ([https://example.com/a?b=1](<https://example.com/a?b=1>)), then [src/main.rs](<xade-file:/w/src/main.rs>)."
        );
        assert_eq!(
            hooks,
            vec![(
                "xade-file:/w/src/main.rs".to_string(),
                PathBuf::from("/w/src/main.rs")
            )]
        );
    }

    #[test]
    fn links_existing_paths_in_text_and_inline_code() {
        let (out, hooks) = run("See src/main.rs:12, `Cargo.toml` and (/abs/x.md).");
        assert_eq!(
            out,
            "See [src/main.rs](<xade-file:/w/src/main.rs>):12, [`Cargo.toml`](<xade-file:/w/Cargo.toml>) and ([/abs/x.md](<xade-file:/abs/x.md>))."
        );
        assert_eq!(hooks.len(), 3);
        assert_eq!(hooks[0].0, "xade-file:/w/src/main.rs");
        assert_eq!(hooks[0].1, PathBuf::from("/w/src/main.rs"));
    }

    #[test]
    fn hooks_existing_markdown_file_links_without_rewriting_them() {
        let text =
            "See [Cargo.toml](file:///w/Cargo.toml), [main](file:///w/src/main.rs#L10-L20), \
                    [spaced](file:///w/my%20file.md), [rel](src/main.rs:12), [abs](/abs/x.md#top).";
        let (out, hooks) = run(text);
        assert_eq!(out, text);
        assert_eq!(
            hooks,
            vec![
                (
                    "file:///w/Cargo.toml".into(),
                    PathBuf::from("/w/Cargo.toml")
                ),
                (
                    "file:///w/src/main.rs#L10-L20".into(),
                    PathBuf::from("/w/src/main.rs")
                ),
                (
                    "file:///w/my%20file.md".into(),
                    PathBuf::from("/w/my file.md")
                ),
                ("src/main.rs:12".into(), PathBuf::from("/w/src/main.rs")),
                ("/abs/x.md#top".into(), PathBuf::from("/abs/x.md")),
            ]
        );
    }

    #[test]
    fn parses_windows_file_urls() {
        assert_eq!(
            link_dest_path("file:///C:/Users/me/notes.md#L5", Path::new("/w")),
            Some(PathBuf::from("C:/Users/me/notes.md"))
        );
        assert_eq!(link_dest_path("mailto:a@b.com", Path::new("/w")), None);
        assert_eq!(link_dest_path("conversation://abc", Path::new("/w")), None);
    }

    #[test]
    fn leaves_missing_paths_code_blocks_and_web_links_alone() {
        for text in [
            "and/or e.g. src/nope.rs",
            "```\nsrc/main.rs\n```",
            "[src/main.rs](https://x.y)",
            "[missing](file:///w/nope.rs)",
        ] {
            let (out, hooks) = run(text);
            assert_eq!(out, text);
            assert!(hooks.is_empty(), "{text}");
        }
    }

    #[test]
    fn escapes_markdown_in_link_text() {
        let (out, _) = run("edit my_mod.rs now");
        assert_eq!(out, "edit [my\\_mod.rs](<xade-file:/w/my_mod.rs>) now");
    }

    #[test]
    fn blocks_of_one_message_keep_their_own_links() {
        let ctx = egui::Context::default();
        let mut cache = CommonMarkCache::default();
        let mut links = PathLinks::default();
        let dir = std::env::temp_dir();
        let id = Uuid::new_v4();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            // Same message and length: only the block tells them apart.
            links.markdown_block(ui, &mut cache, &dir, (id, 0), "first", None);
            links.markdown_block(ui, &mut cache, &dir, (id, 1), "other", None);
        })
        .drop_without_applying_deltas();
        assert_eq!(links.linked[&(id, 0, 5)].text, "first");
        assert_eq!(links.linked[&(id, 1, 5)].text, "other");
    }

    #[test]
    fn link_hooks_live_only_while_their_block_draws() {
        let ctx = egui::Context::default();
        let mut cache = CommonMarkCache::default();
        let mut links = PathLinks::default();
        let dir = tempfile_dir();
        let file = dir.join("a.rs");
        std::fs::write(&file, "").unwrap();
        let id = Uuid::new_v4();
        let text = format!("see a.rs and [a](file://{})", file.display());
        ctx.run_ui(egui::RawInput::default(), |ui| {
            links.markdown(ui, &mut cache, &dir, id, &text, None);
        })
        .drop_without_applying_deltas();
        assert_eq!(
            links.linked[&(id, 0, text.len())].hooks.len(),
            2,
            "both plain path and file:// markdown link are hooked"
        );
        assert!(cache.link_hooks().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tempfile_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xade-links-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn linked_markdown_renders_and_registers_hooks() {
        let ctx = egui::Context::default();
        let mut cache = CommonMarkCache::default();
        let mut links = PathLinks::default();
        let dir = std::env::temp_dir();
        let id = Uuid::new_v4();
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(links
                    .markdown(ui, &mut cache, &dir, id, "plain `text`", None)
                    .is_none());
            })
            .drop_without_applying_deltas();
        }
    }
}
