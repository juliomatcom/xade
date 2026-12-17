//! Lightweight symbol extraction for Rust, TypeScript/JavaScript and Python: comments and strings
//! are blanked, then a brace (or indent) scan finds each declaration, its header and its extent.
//! Not a parser: a wrong guess only moves a node, and other languages fall back to one node per file.

use std::collections::BTreeMap;

use super::model::ChangeKind;
use crate::workspace::diff::model::{DiffData, Kind, Row};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Rust,
    Script,
    Python,
    Other,
}

pub fn lang_of(path: &str) -> Lang {
    match path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()) {
        Some(e) => match e.as_str() {
            "rs" => Lang::Rust,
            "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" => Lang::Script,
            "py" => Lang::Python,
            _ => Lang::Other,
        },
        None => Lang::Other,
    }
}

/// Tests by location or name: `tests/`, `__tests__/`, `*_test.*`, `*.test.*`, `*.spec.*`, `test_*`.
pub fn is_test_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    let mut segs: Vec<&str> = p.split('/').collect();
    let file = segs.pop().unwrap_or_default();
    segs.iter()
        .any(|s| matches!(*s, "tests" | "test" | "__tests__" | "spec" | "specs"))
        || file.contains("_test.")
        || file.contains(".test.")
        || file.contains(".spec.")
        || file.contains("_spec.")
        || file.starts_with("test_")
        || file == "conftest.py"
}

/// One declaration. Lines are 1-based and inclusive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    /// The declared name.
    pub name: String,
    /// `Container::name` (`Container.name` outside Rust), or `name` at the top level.
    pub qualified: String,
    pub start: usize,
    /// Last line of the declaration header (up to the opening `{`, `:` or `;`).
    pub sig_end: usize,
    pub end: usize,
    /// The header with whitespace normalized: equal headers mean an unchanged signature.
    pub header: String,
    pub is_test: bool,
}

/// A symbol touched by a diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedSymbol {
    pub symbol: Symbol,
    pub change: ChangeKind,
    pub added: usize,
    pub removed: usize,
    pub is_test: bool,
    /// The node stands for the whole file: no declaration was found or touched.
    pub file_level: bool,
}

/// The symbols of `text`, sorted by start line.
pub fn extract(path: &str, text: &str) -> Vec<Symbol> {
    let lang = lang_of(path);
    let lines = sanitize(text, lang);
    let mut syms = match lang {
        Lang::Rust | Lang::Script => extract_braced(&lines, lang),
        Lang::Python => extract_python(&lines),
        Lang::Other => Vec::new(),
    };
    syms.sort_by_key(|s| (s.start, s.end));
    syms
}

/// The innermost symbol containing `line`.
pub fn enclosing(syms: &[Symbol], line: usize) -> Option<&Symbol> {
    syms.iter()
        .filter(|s| s.start <= line && line <= s.end)
        .max_by_key(|s| s.start)
}

/// The file's own name as the symbol of a file-level node.
pub fn file_symbol(path: &str, lines: usize) -> Symbol {
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    Symbol {
        qualified: name.clone(),
        name,
        start: 1,
        sig_end: 1,
        end: lines.max(1),
        header: String::new(),
        is_test: false,
    }
}

/// The symbols a file's diff touches, classified. A file with no symbols (other languages, or
/// changes outside every declaration) yields one file-level node.
pub fn changed_symbols(path: &str, old: &str, new: &str, diff: &DiffData) -> Vec<ChangedSymbol> {
    let (old_lines, new_lines) = changed_lines(diff);
    let file_level = |added: usize, removed: usize| {
        let change = if old.is_empty() {
            ChangeKind::Added
        } else if new.is_empty() {
            ChangeKind::Deleted
        } else {
            ChangeKind::Body
        };
        let lines = if new.is_empty() { old } else { new }.lines().count();
        let symbol = file_symbol(path, lines);
        let is_test = is_test_path(path);
        ChangedSymbol {
            symbol,
            change,
            added,
            removed,
            is_test,
            file_level: true,
        }
    };
    if lang_of(path) == Lang::Other {
        return vec![file_level(diff.added, diff.removed)];
    }
    let (old_syms, new_syms) = (extract(path, old), extract(path, new));
    let (old_own, old_left) = own_counts(&old_syms, &old_lines);
    let (new_own, new_left) = own_counts(&new_syms, &new_lines);

    type Key = (String, usize);
    let keyed = |syms: &[Symbol]| {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        syms.iter()
            .enumerate()
            .map(|(i, s)| {
                let n = seen.entry(s.qualified.clone()).or_default();
                *n += 1;
                ((s.qualified.clone(), *n), i)
            })
            .collect::<BTreeMap<Key, usize>>()
    };
    let (old_keys, new_keys) = (keyed(&old_syms), keyed(&new_syms));
    let test_path = is_test_path(path);
    let mut out = Vec::new();
    for (key, &ni) in &new_keys {
        let n = &new_syms[ni];
        let (change, added, removed, symbol) = match old_keys.get(key) {
            Some(&oi) => {
                let o = &old_syms[oi];
                if old_own[oi] + new_own[ni] == 0 {
                    continue;
                }
                let change = if o.header != n.header {
                    ChangeKind::Signature
                } else {
                    ChangeKind::Body
                };
                (change, new_own[ni], old_own[oi], n.clone())
            }
            None => (ChangeKind::Added, new_own[ni], 0, n.clone()),
        };
        out.push(ChangedSymbol {
            is_test: test_path || symbol.is_test,
            symbol,
            change,
            added,
            removed,
            file_level: false,
        });
    }
    for (key, &oi) in &old_keys {
        if new_keys.contains_key(key) {
            continue;
        }
        let o = &old_syms[oi];
        out.push(ChangedSymbol {
            is_test: test_path || o.is_test,
            symbol: o.clone(),
            change: ChangeKind::Deleted,
            added: 0,
            removed: old_own[oi],
            file_level: false,
        });
    }
    if out.is_empty() && old_left + new_left > 0 {
        out.push(file_level(new_left, old_left));
    }
    out.sort_by(|a, b| {
        (&a.symbol.qualified, a.symbol.start).cmp(&(&b.symbol.qualified, b.symbol.start))
    });
    out
}

/// The changed 1-based lines of both sides of a diff.
fn changed_lines(diff: &DiffData) -> (Vec<usize>, Vec<usize>) {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    for row in &diff.rows {
        if let Row::Pair(l, r) = row {
            if let Some(c) = l.as_ref().filter(|c| c.kind == Kind::Del) {
                old.push(c.line_no);
            }
            if let Some(c) = r.as_ref().filter(|c| c.kind == Kind::Add) {
                new.push(c.line_no);
            }
        }
    }
    (old, new)
}

/// How many changed lines each symbol owns (the innermost symbol around a line owns it), and how
/// many belong to none.
fn own_counts(syms: &[Symbol], lines: &[usize]) -> (Vec<usize>, usize) {
    let mut own = vec![0; syms.len()];
    let mut left = 0;
    for &line in lines {
        let hit = syms
            .iter()
            .enumerate()
            .filter(|(_, s)| s.start <= line && line <= s.end)
            .max_by_key(|(_, s)| s.start)
            .map(|(i, _)| i);
        match hit {
            Some(i) => own[i] += 1,
            None => left += 1,
        }
    }
    (own, left)
}

// ---- Blanking comments and strings -----------------------------------------------------------

/// One line of code with comment and string contents replaced by spaces.
struct Line {
    code: String,
    /// The line starts inside a multi-line string or block comment.
    in_string: bool,
}

#[derive(Clone, Copy)]
enum St {
    Code,
    LineComment,
    Block(u32),
    Str {
        quote: char,
        /// `Some(n)`: a Rust raw string closed by `"` and `n` hashes.
        hashes: Option<usize>,
        triple: bool,
    },
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn sanitize(text: &str, lang: Lang) -> Vec<Line> {
    let ch: Vec<char> = text.chars().collect();
    let at = |k: usize| ch.get(k).copied();
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut st = St::Code;
    let mut start_in = false;
    let mut i = 0;
    while i < ch.len() {
        let c = ch[i];
        if c == '\r' {
            i += 1;
            continue;
        }
        if c == '\n' {
            if let St::Str {
                quote,
                hashes: None,
                triple: false,
            } = st
            {
                let multi = (lang == Lang::Rust && quote == '"') || quote == '`';
                if !multi && !(i > 0 && ch[i - 1] == '\\') {
                    st = St::Code;
                }
            }
            if matches!(st, St::LineComment) {
                st = St::Code;
            }
            out.push(Line {
                code: std::mem::take(&mut cur),
                in_string: start_in,
            });
            start_in = matches!(st, St::Block(_) | St::Str { .. });
            i += 1;
            continue;
        }
        match st {
            St::LineComment => {
                cur.push(' ');
                i += 1;
            }
            St::Block(depth) => {
                if lang != Lang::Python && c == '*' && at(i + 1) == Some('/') {
                    cur.push_str("  ");
                    i += 2;
                    st = if depth <= 1 {
                        St::Code
                    } else {
                        St::Block(depth - 1)
                    };
                } else if lang == Lang::Rust && c == '/' && at(i + 1) == Some('*') {
                    cur.push_str("  ");
                    i += 2;
                    st = St::Block(depth + 1);
                } else {
                    cur.push(' ');
                    i += 1;
                }
            }
            St::Str {
                quote,
                hashes,
                triple,
            } => {
                if let Some(n) = hashes {
                    if c == '"' && (1..=n).all(|k| at(i + k) == Some('#')) {
                        cur.push('"');
                        cur.extend(std::iter::repeat_n('#', n));
                        i += 1 + n;
                        st = St::Code;
                    } else {
                        cur.push(' ');
                        i += 1;
                    }
                } else if c == '\\' {
                    cur.push(' ');
                    if at(i + 1).is_some_and(|n| n != '\n' && n != '\r') {
                        cur.push(' ');
                        i += 2;
                    } else {
                        i += 1;
                    }
                } else if triple {
                    if c == quote && at(i + 1) == Some(quote) && at(i + 2) == Some(quote) {
                        cur.extend([quote; 3]);
                        i += 3;
                        st = St::Code;
                    } else {
                        cur.push(' ');
                        i += 1;
                    }
                } else if c == quote {
                    cur.push(c);
                    i += 1;
                    st = St::Code;
                } else {
                    cur.push(' ');
                    i += 1;
                }
            }
            St::Code => match c {
                '/' if lang != Lang::Python && at(i + 1) == Some('/') => {
                    st = St::LineComment;
                    cur.push_str("  ");
                    i += 2;
                }
                '/' if lang != Lang::Python && at(i + 1) == Some('*') => {
                    st = St::Block(1);
                    cur.push_str("  ");
                    i += 2;
                }
                '#' if lang == Lang::Python => {
                    st = St::LineComment;
                    cur.push(' ');
                    i += 1;
                }
                '"' | '\'' | '`' => {
                    let quote = c;
                    if quote == '`' && lang != Lang::Script {
                        cur.push(c);
                        i += 1;
                        continue;
                    }
                    if quote == '\'' && lang == Lang::Rust {
                        // A char literal, else a lifetime.
                        if at(i + 1) == Some('\\') || at(i + 2) == Some('\'') {
                            st = St::Str {
                                quote,
                                hashes: None,
                                triple: false,
                            };
                        }
                        cur.push(c);
                        i += 1;
                        continue;
                    }
                    let triple = lang == Lang::Python
                        && at(i + 1) == Some(quote)
                        && at(i + 2) == Some(quote);
                    st = St::Str {
                        quote,
                        hashes: None,
                        triple,
                    };
                    let n = if triple { 3 } else { 1 };
                    cur.extend(std::iter::repeat_n(quote, n));
                    i += n;
                }
                'r' if lang == Lang::Rust
                    && (i == 0
                        || !is_ident(ch[i - 1])
                        || (ch[i - 1] == 'b' && (i < 2 || !is_ident(ch[i - 2])))) =>
                {
                    let n = ch[i + 1..].iter().take_while(|&&c| c == '#').count();
                    if at(i + 1 + n) == Some('"') {
                        cur.push('r');
                        cur.extend(std::iter::repeat_n('#', n));
                        cur.push('"');
                        i += n + 2;
                        st = St::Str {
                            quote: '"',
                            hashes: Some(n),
                            triple: false,
                        };
                    } else {
                        cur.push(c);
                        i += 1;
                    }
                }
                _ => {
                    cur.push(c);
                    i += 1;
                }
            },
        }
    }
    out.push(Line {
        code: cur,
        in_string: start_in,
    });
    out
}

// ---- Rust and TypeScript/JavaScript ------------------------------------------------------------

#[derive(Clone, Default)]
struct Frame {
    /// Declarations are looked for directly inside (the file, an `impl`, a class, a `mod`).
    container: bool,
    class: bool,
    test: bool,
    /// The prefix of the symbols declared inside.
    name: Option<String>,
    /// The symbol this frame is the body of.
    sym: Option<usize>,
}

struct Pending {
    name: Option<String>,
    /// What children are prefixed with.
    container_name: Option<String>,
    container: bool,
    class: bool,
    test: bool,
    /// `const`/`let`/`type`: ends at `;` (or the end of the line in JS), its header stops at `=`.
    value: bool,
    start: usize,
    /// `stack.len()` where the declaration began.
    depth: usize,
    paren: i32,
    header: String,
    owner: Option<String>,
}

struct Ex {
    lang: Lang,
    symbols: Vec<Symbol>,
    stack: Vec<Frame>,
    pending: Option<Pending>,
}

const KEYWORDS: [&str; 18] = [
    "if", "for", "while", "switch", "catch", "with", "return", "else", "do", "try", "new", "super",
    "this", "typeof", "await", "yield", "throw", "delete",
];

fn word(s: &str) -> &str {
    let end = s
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(s.len());
    &s[..end]
}

fn ident(s: &str) -> &str {
    let end = s.find(|c: char| !is_ident(c)).unwrap_or(s.len());
    &s[..end]
}

/// The byte just past the `]` closing the `[` that `s` starts with.
fn past_bracket(s: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// `s` without a leading `<...>` group.
fn skip_generics(s: &str) -> &str {
    if !s.starts_with('<') {
        return s;
    }
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => {
                depth -= 1;
                if depth == 0 {
                    return s[i + 1..].trim_start();
                }
            }
            _ => {}
        }
    }
    ""
}

fn pending_for(
    name: Option<&str>,
    top: &Frame,
    start: usize,
    depth: usize,
    kind: PendingKind,
) -> Pending {
    Pending {
        name: name.filter(|n| !n.is_empty()).map(str::to_string),
        container_name: kind.child_prefix.map(str::to_string).or_else(|| {
            kind.is_container
                .then(|| name.map(str::to_string))
                .flatten()
        }),
        container: kind.is_container,
        class: kind.class,
        test: kind.test,
        value: kind.value,
        start,
        depth,
        paren: 0,
        header: String::new(),
        owner: top.name.clone(),
    }
}

#[derive(Default)]
struct PendingKind<'a> {
    is_container: bool,
    class: bool,
    test: bool,
    value: bool,
    /// Overrides the container name (`impl Trait for Foo` names its children `Foo`).
    child_prefix: Option<&'a str>,
}

fn detect_rust(
    line: &str,
    attr_test: bool,
    top: &Frame,
    start: usize,
    depth: usize,
) -> Option<Pending> {
    let mut rest = line.trim_start();
    let mut test = attr_test || top.test;
    while rest.starts_with("#[") {
        let end = past_bracket(&rest[1..]).map(|e| e + 1)?;
        if rest[..end].contains("test") {
            test = true;
        }
        rest = rest[end..].trim_start();
    }
    loop {
        let w = word(rest);
        let after = rest[w.len()..].trim_start();
        match w {
            "pub" => {
                rest = after;
                if rest.starts_with('(') {
                    rest = rest.find(')').map_or("", |i| rest[i + 1..].trim_start());
                }
            }
            "async" | "unsafe" | "default" | "safe" => rest = after,
            "extern" => {
                rest = after;
                if rest.starts_with('"') {
                    rest = rest[1..]
                        .find('"')
                        .map_or("", |i| rest[i + 2..].trim_start());
                }
            }
            "const" if matches!(word(after), "fn" | "unsafe" | "async" | "extern") => rest = after,
            _ => break,
        }
    }
    let w = word(rest);
    let after = rest[w.len()..].trim_start();
    let kind = |value: bool, is_container: bool| PendingKind {
        is_container,
        test,
        value,
        ..PendingKind::default()
    };
    match w {
        "fn" => Some(pending_for(
            Some(ident(after)),
            top,
            start,
            depth,
            kind(false, false),
        )),
        "struct" | "enum" | "union" => Some(pending_for(
            Some(ident(after)),
            top,
            start,
            depth,
            kind(false, false),
        )),
        "type" => Some(pending_for(
            Some(ident(after)),
            top,
            start,
            depth,
            kind(true, false),
        )),
        "trait" => Some(pending_for(
            Some(ident(after)),
            top,
            start,
            depth,
            kind(false, true),
        )),
        "const" | "static" => {
            let after = after.strip_prefix("mut ").unwrap_or(after).trim_start();
            let name = ident(after);
            (name != "_").then(|| pending_for(Some(name), top, start, depth, kind(true, false)))
        }
        "macro_rules" if after.starts_with('!') => {
            let name = ident(after[1..].trim_start());
            Some(pending_for(
                Some(name),
                top,
                start,
                depth,
                kind(false, false),
            ))
        }
        "mod" => {
            let name = ident(after);
            let mut k = kind(false, true);
            k.test = test || matches!(name, "tests" | "test");
            Some(pending_for(None, top, start, depth, k))
        }
        "impl" => {
            let text = skip_generics(after);
            let ty = text.rsplit_once(" for ").map_or(text, |(_, t)| t);
            let ty = ty
                .trim_start_matches(['&', '!', ' '])
                .trim_start_matches("mut ")
                .trim_start_matches("dyn ");
            let path_end = ty
                .find(|c: char| !(is_ident(c) || c == ':'))
                .unwrap_or(ty.len());
            let name = ty[..path_end].rsplit("::").next().unwrap_or_default();
            let mut k = kind(false, true);
            k.child_prefix = Some(name).filter(|n| !n.is_empty());
            Some(pending_for(None, top, start, depth, k))
        }
        _ => None,
    }
}

fn detect_script(line: &str, top: &Frame, start: usize, depth: usize) -> Option<Pending> {
    let mut rest = line.trim_start();
    loop {
        let w = word(rest);
        let is_mod = matches!(
            w,
            "export"
                | "default"
                | "declare"
                | "abstract"
                | "async"
                | "public"
                | "private"
                | "protected"
                | "static"
                | "readonly"
                | "override"
                | "accessor"
                | "get"
                | "set"
        );
        let after = rest[w.len()..].trim_start();
        // `get(x)` or `static = 1` name a member; they are not modifiers.
        if !is_mod || after.is_empty() || after.starts_with(['(', '=', ':', '<', '?', ';', ',']) {
            break;
        }
        rest = after;
    }
    let rest = rest.trim_start_matches('*').trim_start();
    let w = word(rest);
    let after = rest[w.len()..].trim_start();
    let kind = |value: bool, is_container: bool, class: bool| PendingKind {
        is_container,
        class,
        value,
        ..PendingKind::default()
    };
    match w {
        "function" => {
            let after = after.trim_start_matches('*').trim_start();
            Some(pending_for(
                Some(ident(after)),
                top,
                start,
                depth,
                kind(false, false, false),
            ))
        }
        "class" => Some(pending_for(
            Some(ident(after)),
            top,
            start,
            depth,
            kind(false, true, true),
        )),
        "interface" => Some(pending_for(
            Some(ident(after)),
            top,
            start,
            depth,
            kind(false, false, false),
        )),
        "enum" => Some(pending_for(
            Some(ident(after)),
            top,
            start,
            depth,
            kind(false, false, false),
        )),
        "type" => {
            let name = ident(after);
            let tail = after[name.len()..].trim_start();
            (!name.is_empty() && tail.starts_with(['=', '<']))
                .then(|| pending_for(Some(name), top, start, depth, kind(true, false, false)))
        }
        "namespace" | "module" => Some(pending_for(
            None,
            top,
            start,
            depth,
            kind(false, true, false),
        )),
        "const" | "let" | "var" if !top.class => {
            if w == "const" && word(after) == "enum" {
                let after = after[4..].trim_start();
                return Some(pending_for(
                    Some(ident(after)),
                    top,
                    start,
                    depth,
                    kind(false, false, false),
                ));
            }
            let name = ident(after);
            let tail = after[name.len()..].trim_start();
            (!name.is_empty() && tail.starts_with(['=', ':']))
                .then(|| pending_for(Some(name), top, start, depth, kind(true, false, false)))
        }
        _ if top.class => {
            let name = ident(rest);
            if name.is_empty() || KEYWORDS.contains(&name) {
                return None;
            }
            let tail = rest[name.len()..].trim_start();
            let tail = tail.strip_prefix('?').unwrap_or(tail).trim_start();
            let tail = skip_generics(tail);
            if tail.starts_with('(') {
                Some(pending_for(
                    Some(name),
                    top,
                    start,
                    depth,
                    kind(false, false, false),
                ))
            } else if tail.starts_with(['=', ':']) && line.contains("=>") {
                Some(pending_for(
                    Some(name),
                    top,
                    start,
                    depth,
                    kind(true, false, false),
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// A header with runs of whitespace collapsed, so a reformatted signature compares equal.
fn normalize(h: &str) -> String {
    h.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("( ", "(")
        .replace(" )", ")")
        .replace(",)", ")")
}

/// A value declaration's header ends at its `=>` or its `=`.
fn value_header(h: &str) -> &str {
    if let Some(i) = h.find("=>") {
        return &h[..i + 2];
    }
    let b = h.as_bytes();
    for i in 0..b.len() {
        if b[i] == b'='
            && b.get(i + 1) != Some(&b'=')
            && (i == 0 || !matches!(b[i - 1], b'=' | b'!' | b'<' | b'>'))
        {
            return &h[..i];
        }
    }
    h
}

impl Ex {
    fn top(&self) -> Frame {
        self.stack.last().cloned().unwrap_or_default()
    }

    /// Records the pending declaration as a symbol of this header and returns its index.
    fn make_symbol(&mut self, p: &Pending, sig_end: usize) -> Option<usize> {
        let name = p.name.clone()?;
        let sep = if self.lang == Lang::Rust { "::" } else { "." };
        let qualified = match &p.owner {
            Some(o) => format!("{o}{sep}{name}"),
            None => name.clone(),
        };
        let header = if p.value {
            value_header(&p.header)
        } else {
            &p.header
        };
        self.symbols.push(Symbol {
            name,
            qualified,
            start: p.start,
            sig_end,
            end: sig_end,
            header: normalize(header),
            is_test: p.test,
        });
        Some(self.symbols.len() - 1)
    }

    fn scan_line(&mut self, ln: usize, code: &str) {
        for ch in code.chars() {
            match ch {
                '{' => {
                    let top = self.top();
                    let bind = self.pending.as_ref().is_some_and(|p| {
                        p.paren <= 0
                            && self.stack.len() == p.depth
                            && (!p.value
                                || p.header.contains("=>")
                                || p.header.contains("function"))
                    });
                    if bind {
                        if let Some(p) = self.pending.take() {
                            let sym = self.make_symbol(&p, ln);
                            self.stack.push(Frame {
                                container: p.container,
                                class: p.class,
                                test: p.test || top.test,
                                name: p.container_name,
                                sym,
                            });
                        }
                    } else {
                        if let Some(p) = self
                            .pending
                            .as_mut()
                            .filter(|p| self.stack.len() == p.depth)
                        {
                            p.header.push(ch);
                        }
                        self.stack.push(Frame {
                            test: top.test,
                            ..Frame::default()
                        });
                    }
                }
                '}' => {
                    if self.stack.len() > 1 {
                        if let Some(f) = self.stack.pop() {
                            if let Some(i) = f.sym {
                                self.symbols[i].end = ln;
                            }
                        }
                    }
                    if let Some(p) = self
                        .pending
                        .as_mut()
                        .filter(|p| self.stack.len() == p.depth)
                    {
                        p.header.push(ch);
                    }
                }
                ';' => {
                    let done = self
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.paren <= 0 && self.stack.len() == p.depth);
                    if done {
                        self.finish_bodyless(ln);
                    }
                }
                _ => {
                    let depth = self.stack.len();
                    if let Some(p) = self.pending.as_mut().filter(|p| p.depth == depth) {
                        match ch {
                            '(' | '[' => p.paren += 1,
                            ')' | ']' => p.paren -= 1,
                            _ => {}
                        }
                        p.header.push(ch);
                    }
                }
            }
        }
        if let Some(p) = self.pending.as_mut() {
            p.header.push(' ');
        }
    }

    fn finish_bodyless(&mut self, ln: usize) {
        if let Some(p) = self.pending.take() {
            self.make_symbol(&p, ln);
        }
    }

    /// A JS value declaration without a `;` ends with the line unless the expression goes on.
    fn end_of_line(&mut self, ln: usize, code: &str) {
        if self.lang != Lang::Script {
            return;
        }
        let done = self
            .pending
            .as_ref()
            .is_some_and(|p| p.value && p.paren <= 0 && self.stack.len() == p.depth);
        if !done {
            return;
        }
        let t = code.trim_end();
        let goes_on = t.ends_with("=>")
            || t.ends_with([
                '=', ',', '+', '-', '*', '/', '&', '|', '?', ':', '(', '.', '[', '<',
            ]);
        if !goes_on {
            self.finish_bodyless(ln);
        }
    }
}

fn extract_braced(lines: &[Line], lang: Lang) -> Vec<Symbol> {
    let mut ex = Ex {
        lang,
        symbols: Vec::new(),
        stack: vec![Frame {
            container: true,
            ..Frame::default()
        }],
        pending: None,
    };
    let mut attr_test = false;
    for (i, line) in lines.iter().enumerate() {
        let ln = i + 1;
        let t = line.code.trim();
        if t.is_empty() {
            continue;
        }
        let top = ex.top();
        if ex.pending.is_none() && top.container {
            let is_attr = match lang {
                Lang::Rust => t.starts_with("#[") && t.ends_with(']'),
                _ => t.starts_with('@'),
            };
            if is_attr {
                attr_test |= t.contains("test");
                continue;
            }
            ex.pending = match lang {
                Lang::Rust => detect_rust(t, attr_test, &top, ln, ex.stack.len()),
                _ => detect_script(t, &top, ln, ex.stack.len()),
            };
            attr_test = false;
        }
        ex.scan_line(ln, &line.code);
        ex.end_of_line(ln, &line.code);
    }
    let last = lines.len();
    // Declarations whose body never closed run to the end of the file.
    for f in ex.stack.iter().skip(1) {
        if let Some(i) = f.sym {
            ex.symbols[i].end = last;
        }
    }
    ex.symbols
}

// ---- Python ------------------------------------------------------------------------------------

struct PyOpen {
    sym: usize,
    indent: usize,
    is_def: bool,
    /// The class chain this symbol's children are qualified with.
    prefix: Option<String>,
}

fn py_decl(t: &str) -> Option<(bool, &str)> {
    let t = t.strip_prefix("async ").map_or(t, str::trim_start);
    if let Some(r) = t.strip_prefix("def ") {
        Some((true, ident(r.trim_start())))
    } else {
        t.strip_prefix("class ")
            .map(|r| (false, ident(r.trim_start())))
    }
}

fn extract_python(lines: &[Line]) -> Vec<Symbol> {
    let mut syms: Vec<Symbol> = Vec::new();
    let mut stack: Vec<PyOpen> = Vec::new();
    let mut last_content = 0;
    let mut paren: i32 = 0;
    for (i, line) in lines.iter().enumerate() {
        let ln = i + 1;
        let code = line.code.trim_end();
        let t = code.trim_start();
        let blank = t.is_empty();
        let started_inside = paren > 0;
        for c in code.chars() {
            match c {
                '(' | '[' | '{' => paren += 1,
                ')' | ']' | '}' => paren = (paren - 1).max(0),
                _ => {}
            }
        }
        if blank || started_inside {
            if !blank || line.in_string {
                last_content = ln;
            }
            continue;
        }
        let indent = code.len() - t.len();
        while stack.last().is_some_and(|o| o.indent >= indent) {
            if let Some(o) = stack.pop() {
                syms[o.sym].end = last_content;
            }
        }
        last_content = ln;
        let Some((is_def, name)) = py_decl(t) else {
            continue;
        };
        if name.is_empty() || stack.last().is_some_and(|o| o.is_def) {
            continue;
        }
        let owner = stack.last().and_then(|o| o.prefix.clone());
        let qualified = match &owner {
            Some(o) => format!("{o}.{name}"),
            None => name.to_string(),
        };
        // The header runs to the `:` outside brackets, possibly several lines on.
        let (mut header, mut sig_end, mut depth) = (String::new(), ln, 0);
        'scan: for (j, l) in lines.iter().enumerate().skip(i) {
            let text = if j == i { t } else { l.code.as_str() };
            for c in text.chars() {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    ':' if depth == 0 => {
                        sig_end = j + 1;
                        break 'scan;
                    }
                    _ => {}
                }
                header.push(c);
            }
            header.push(' ');
            sig_end = j + 1;
        }
        syms.push(Symbol {
            name: name.to_string(),
            qualified: qualified.clone(),
            start: ln,
            sig_end,
            end: sig_end,
            header: normalize(&header),
            is_test: name.starts_with("test") || name.starts_with("Test"),
        });
        stack.push(PyOpen {
            sym: syms.len() - 1,
            indent,
            is_def,
            prefix: (!is_def).then_some(qualified),
        });
    }
    for o in stack {
        syms[o.sym].end = last_content.max(syms[o.sym].sig_end);
    }
    syms
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::path::Path;

    fn names(path: &str, text: &str) -> Vec<(String, usize, usize)> {
        extract(path, text)
            .into_iter()
            .map(|s| (s.qualified, s.start, s.end))
            .collect()
    }

    fn change(path: &str, old: &str, new: &str) -> Vec<(String, ChangeKind)> {
        let diff = DiffData::from_texts(Path::new(path), old, new);
        changed_symbols(path, old, new, &diff)
            .into_iter()
            .map(|c| (c.symbol.qualified, c.change))
            .collect()
    }

    const RUST: &str = r#"use std::fmt;

/// Docs { not a brace
pub struct Point {
    x: i32,
}

impl Point {
    pub fn new(x: i32) -> Self {
        let s = "}{";
        Point { x }
    }

    pub async fn len(
        &self,
        scale: u32,
    ) -> usize {
        'a: loop { break 'a; }
        let c = '}';
        1
    }
}

impl fmt::Display for Point {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { Ok(()) }
}

const LIMIT: usize = 10;

pub trait Shape {
    fn area(&self) -> f32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_works() {
        assert!(true);
    }
}
"#;

    #[test]
    fn extracts_rust_declarations_with_scopes() {
        let got = names("src/p.rs", RUST);
        let q: Vec<&str> = got.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(
            q,
            [
                "Point",
                "Point::new",
                "Point::len",
                "Point::fmt",
                "LIMIT",
                "Shape",
                "Shape::area",
                "it_works",
            ]
        );
        let by = |n: &str| got.iter().find(|g| g.0 == n).unwrap().clone();
        assert_eq!(by("Point"), ("Point".into(), 4, 6));
        assert_eq!(by("Point::new"), ("Point::new".into(), 9, 12));
        // A multi-line signature and a lifetime/char literal do not confuse the scan.
        assert_eq!(by("Point::len"), ("Point::len".into(), 14, 21));
        assert_eq!(by("LIMIT").1, 28);
        let syms = extract("src/p.rs", RUST);
        let test = syms.iter().find(|s| s.name == "it_works").unwrap();
        assert!(test.is_test);
        assert!(!syms.iter().find(|s| s.name == "new").unwrap().is_test);
        assert_eq!(syms.iter().find(|s| s.name == "len").unwrap().sig_end, 17);
    }

    #[test]
    fn extracts_typescript_declarations() {
        let ts = r#"import { a } from './a'

export interface Opts { x: number }

export class Repo {
  private cache = new Map()
  constructor(private db: Db) {
    this.db = db
  }

  async load(id: string): Promise<User> {
    if (id) { return this.db.get(id) }
    return null
  }

  render = () => {
    return 1
  }
}

export const helper = (a: number) => a + 1

export function top(x) {
  const inner = () => 2
  return inner()
}

const LIMIT = 5
const other = 6
"#;
        let got = names("src/r.ts", ts);
        let q: Vec<&str> = got.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(
            q,
            [
                "Opts",
                "Repo",
                "Repo.constructor",
                "Repo.load",
                "Repo.render",
                "helper",
                "top",
                "LIMIT",
                "other",
            ]
        );
        let by = |n: &str| got.iter().find(|g| g.0 == n).unwrap().clone();
        assert_eq!(by("Repo").1, 5);
        assert_eq!(by("Repo").2, 19);
        assert_eq!(by("Repo.load").2, 14);
        assert_eq!((by("helper").1, by("helper").2), (21, 21));
        assert_eq!((by("top").1, by("top").2), (23, 26));
        assert_eq!((by("LIMIT").1, by("LIMIT").2), (28, 28));
    }

    #[test]
    fn extracts_python_declarations() {
        let py = r#"import os

@decorator
def top(a,
        b):
    """Doc
    string"""
    def nested():
        pass
    return a

class Repo(Base):
    x = 1

    def load(self, id):
        # comment
        return id

    async def save(self):
        pass


def test_it():
    assert True
"#;
        let got = names("repo.py", py);
        let q: Vec<&str> = got.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(q, ["top", "Repo", "Repo.load", "Repo.save", "test_it"]);
        let by = |n: &str| got.iter().find(|g| g.0 == n).unwrap().clone();
        assert_eq!((by("top").1, by("top").2), (4, 10));
        assert_eq!(by("Repo").2, 20);
        assert_eq!(by("Repo.load").2, 17);
        assert!(extract("repo.py", py)
            .iter()
            .any(|s| s.name == "test_it" && s.is_test));
        let top = extract("repo.py", py)
            .into_iter()
            .find(|s| s.name == "top")
            .unwrap();
        assert_eq!(top.sig_end, 5);
        assert_eq!(top.header, "def top(a, b)");
    }

    #[test]
    fn classifies_signature_body_added_and_deleted() {
        let old = "pub fn keep() {\n    1\n}\n\npub fn sig(a: u32) -> u32 {\n    a\n}\n\npub fn body() {\n    let x = 1;\n}\n\npub fn gone() {}\n\npub fn oneline() { 1 }\n";
        let new = "pub fn keep() {\n    1\n}\n\npub fn sig(a: u32, b: u32) -> u32 {\n    a\n}\n\npub fn body() {\n    let x = 2;\n}\n\npub fn fresh() {}\n\npub fn oneline() { 2 }\n";
        let got = change("a.rs", old, new);
        assert_eq!(
            got,
            vec![
                ("body".into(), ChangeKind::Body),
                ("fresh".into(), ChangeKind::Added),
                ("gone".into(), ChangeKind::Deleted),
                ("oneline".into(), ChangeKind::Body),
                ("sig".into(), ChangeKind::Signature),
            ]
        );
    }

    #[test]
    fn a_nested_symbol_does_not_change_its_container() {
        let old = "class A {\n  m() {\n    return 1\n  }\n}\n";
        let new = "class A {\n  m() {\n    return 2\n  }\n}\n";
        assert_eq!(
            change("a.ts", old, new),
            vec![("A.m".into(), ChangeKind::Body)]
        );
    }

    #[test]
    fn other_languages_and_stray_lines_fall_back_to_the_file() {
        assert_eq!(
            change("notes.md", "a\n", "b\n"),
            vec![("notes.md".into(), ChangeKind::Body)]
        );
        assert_eq!(
            change("src/new.go", "", "package x\n"),
            vec![("new.go".into(), ChangeKind::Added)]
        );
        // Only an import changed: no declaration is touched.
        assert_eq!(
            change(
                "a.ts",
                "import a from 'a'\nfunction f() {}\n",
                "import b from 'b'\nfunction f() {}\n"
            ),
            vec![("a.ts".into(), ChangeKind::Body)]
        );
    }

    #[test]
    fn a_deleted_file_deletes_its_symbols() {
        let old = "fn a() {}\nfn b() {}\n";
        assert_eq!(
            change("x.rs", old, ""),
            vec![
                ("a".into(), ChangeKind::Deleted),
                ("b".into(), ChangeKind::Deleted),
            ]
        );
    }

    #[test]
    fn marks_test_files() {
        for p in [
            "tests/a.rs",
            "src/__tests__/a.ts",
            "src/a.test.ts",
            "src/a.spec.js",
            "pkg/a_test.go",
            "pkg/test_a.py",
        ] {
            assert!(is_test_path(p), "{p}");
        }
        for p in ["src/a.rs", "src/latest.ts", "src/contest/a.py"] {
            assert!(!is_test_path(p), "{p}");
        }
    }

    #[test]
    fn enclosing_is_the_innermost_symbol() {
        let syms = extract("a.ts", "class A {\n  m() {\n    x()\n  }\n}\n");
        assert_eq!(enclosing(&syms, 3).unwrap().qualified, "A.m");
        assert_eq!(enclosing(&syms, 1).unwrap().qualified, "A");
        assert!(enclosing(&syms, 9).is_none());
    }
}
