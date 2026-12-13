//! Canvases: model-written HTML opened in the system browser inside a sandboxed frame, and the
//! `.html` files chat links to. Views record requests; `App` runs the `Job`s off the UI thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use egui::Color32;

use crate::settings::theme;

const DIR: &str = "xade-canvas";
/// How long a written canvas stays on disk.
const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long the card says the browser opened.
pub const OPENED_FOR: Duration = Duration::from_secs(2);
/// No `allow-same-origin`: the canvas gets an opaque origin, with no cookies, storage or access
/// to files.
const SANDBOX: &str =
    "allow-scripts allow-forms allow-popups allow-modals allow-popups-to-escape-sandbox";

/// Whether a chat link to `path` belongs in the browser.
pub fn is_html(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
}

/// Where a canvas stands, by the hash of its source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Opening,
    Opened(Instant),
}

/// One blocking open.
#[derive(Debug)]
pub enum Job {
    Canvas {
        hash: u64,
        title: String,
        source: String,
        theme_css: String,
        background: String,
    },
    /// Opened as it is, so its relative assets keep working.
    File(PathBuf),
}

/// A finished job; `hash` names a canvas, `None` a file.
#[derive(Debug)]
pub struct Done {
    pub hash: Option<u64>,
    pub result: Result<(), String>,
}

impl Job {
    /// Blocking: writes the page and starts the browser, without waiting for it.
    pub fn run(self) -> Done {
        match self {
            Job::Canvas {
                hash,
                title,
                source,
                theme_css,
                background,
            } => {
                let page = build_wrapper(&title, &source, &theme_css, &background);
                let result = xade_runtime::private_temp_dir(DIR)
                    .ok_or_else(|| crate::i18n::t().chat.canvas_not_private.to_string())
                    .and_then(|dir| {
                        write_canvas(&dir, hash, &page).map_err(|e| {
                            (crate::i18n::t().chat.canvas_write_failed)(&e.to_string())
                        })
                    })
                    .and_then(|path| open_in_browser(&path));
                Done {
                    hash: Some(hash),
                    result,
                }
            }
            Job::File(path) => {
                let result = if path.is_file() {
                    open_in_browser(&path)
                } else {
                    Err((crate::i18n::t().chat.canvas_not_a_file)(
                        &path.display().to_string(),
                    ))
                };
                Done { hash: None, result }
            }
        }
    }
}

#[derive(Default)]
struct Inner {
    status: HashMap<u64, Status>,
    jobs: Vec<Job>,
}

/// Open requests and their progress, shared by every chat window.
#[derive(Default)]
pub struct Canvases {
    inner: RefCell<Inner>,
}

impl Canvases {
    /// `None` when nothing is under way, including once "opened" has been shown long enough.
    pub fn status(&self, hash: u64) -> Option<Status> {
        let status = self.inner.borrow().status.get(&hash).copied()?;
        match status {
            Status::Opened(at) if at.elapsed() >= OPENED_FOR => None,
            status => Some(status),
        }
    }

    /// Asks to open a canvas in the current theme; ignored while it is already opening.
    pub fn open(&self, title: &str, source: &str, hash: u64) {
        let mut inner = self.inner.borrow_mut();
        if inner.status.get(&hash) == Some(&Status::Opening) {
            return;
        }
        inner.status.insert(hash, Status::Opening);
        inner.jobs.push(Job::Canvas {
            hash,
            title: title.to_string(),
            source: source.to_string(),
            theme_css: theme_css(),
            // Light, as a browser's own: a page that sets no colors has black text.
            background: hex(theme::media_bg()),
        });
    }

    pub fn open_file(&self, path: PathBuf) {
        self.inner.borrow_mut().jobs.push(Job::File(path));
    }

    pub fn take_jobs(&self) -> Vec<Job> {
        std::mem::take(&mut self.inner.borrow_mut().jobs)
    }

    /// Records how a canvas's open went.
    pub fn finished(&self, hash: u64, opened: bool) {
        let status = &mut self.inner.borrow_mut().status;
        if opened {
            status.insert(hash, Status::Opened(Instant::now()));
        } else {
            status.remove(&hash);
        }
    }
}

/// `#rrggbb`; the page has nothing to blend an alpha with.
fn hex(color: Color32) -> String {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The theme as CSS variables for the page to use.
fn theme_css() -> String {
    let vars = [
        ("bg", theme::bg_window()),
        ("bg-raised", theme::bg_raised()),
        ("fg", theme::text()),
        ("fg-muted", theme::text_muted()),
        ("accent", theme::accent()),
        ("border", theme::border()),
    ];
    let vars: String = vars
        .into_iter()
        .map(|(name, color)| format!("--xade-{name}:{};", hex(color)))
        .collect();
    format!(":root{{{vars}}}")
}

/// The byte offset just after the `<head …>` tag.
fn after_head(html: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let (at, _) = lower.match_indices("<head").find(|(at, tag)| {
        lower[at + tag.len()..].starts_with(|c: char| c == '>' || c == '/' || c.is_whitespace())
    })?;
    lower[at..].find('>').map(|end| at + end + 1)
}

fn escape_text(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The page the browser opens: `inner` in a sandboxed frame, with `theme_css` in its head.
fn build_wrapper(title: &str, inner: &str, theme_css: &str, background: &str) -> String {
    let style = format!("<style>{theme_css}</style>");
    let mut themed = String::with_capacity(inner.len() + style.len());
    let at = after_head(inner).unwrap_or(0);
    themed.push_str(&inner[..at]);
    themed.push_str(&style);
    themed.push_str(&inner[at..]);
    // Inside a quoted attribute only these two can end or change the value.
    let srcdoc = themed.replace('&', "&amp;").replace('"', "&quot;");
    let title = escape_text(title);
    format!(
        "<!DOCTYPE html>\n\
         <html lang=\"en\">\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\n\
         <title>Xade Code — {title}</title>\n\
         <style>html,body,iframe{{margin:0;padding:0;width:100%;height:100%;border:0;\
         overflow:hidden;background:{background};}}</style>\n\
         </head>\n\
         <body>\n\
         <iframe sandbox=\"{SANDBOX}\" srcdoc=\"{srcdoc}\"></iframe>\n\
         </body>\n\
         </html>\n"
    )
}

/// Writes `<dir>/<hash>.html`, private to the user on unix, dropping old canvases first.
fn write_canvas(dir: &Path, hash: u64, page: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    prune(dir);
    let path = dir.join(format!("{hash:016x}.html"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&path)?.write_all(page.as_bytes())?;
    Ok(path)
}

/// Deletes canvases older than `KEEP`.
fn prune(dir: &Path) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return tracing::warn!(error = %e, "could not prune old canvases"),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > KEEP);
        if old && is_html(&path) {
            if let Err(e) = std::fs::remove_file(&path) {
                tracing::warn!(error = %e, "could not remove an old canvas");
            }
        }
    }
}

/// Hands `path` to the system's handler for it.
fn open_in_browser(path: &Path) -> Result<(), String> {
    // Never through `cmd /C start`: a file name with `&` would run as a command.
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    let mut cmd = Command::new(program);
    cmd.arg(path);
    crate::workspace::diff::modal::try_spawn_detached(cmd)
        .map_err(|e| (crate::i18n::t().chat.canvas_start_failed)(program, &e.to_string()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The frame's document, as the browser reads it back from the attribute.
    fn framed(page: &str) -> String {
        let start = page.find("srcdoc=\"").unwrap() + "srcdoc=\"".len();
        let len = page[start..].find('"').unwrap();
        page[start..start + len]
            .replace("&quot;", "\"")
            .replace("&amp;", "&")
    }

    #[test]
    fn the_wrapper_sandboxes_and_escapes_the_canvas() {
        let inner = "<p title=\"a&amp;b\">x < y & z</p>";
        let page = build_wrapper("A <b> & \"c\"", inner, ":root{}", "#101010");
        assert!(page.contains(&format!("sandbox=\"{SANDBOX}\"")));
        assert!(!page.contains("allow-same-origin"));
        assert!(!page
            .to_ascii_lowercase()
            .contains("content-security-policy"));
        assert!(page.contains("<title>Xade Code — A &lt;b&gt; &amp; &quot;c&quot;</title>"));
        assert!(page.contains("background:#101010;"));
        assert!(page.contains("x < y &amp; z"));
        assert_eq!(framed(&page), format!("<style>:root{{}}</style>{inner}"));
    }

    #[test]
    fn the_theme_goes_into_the_head_or_in_front_of_a_fragment() {
        let css = theme_css();
        for name in ["bg", "bg-raised", "fg", "fg-muted", "accent", "border"] {
            assert!(css.contains(&format!("--xade-{name}:#")), "{name}");
        }
        let themed = |inner: &str| framed(&build_wrapper("t", inner, "X", "#000000"));
        assert_eq!(
            themed("<html><head><title>a</title></head></html>"),
            "<html><head><style>X</style><title>a</title></head></html>"
        );
        assert_eq!(
            themed("<!doctype html><HEAD lang=\"en\"><body>"),
            "<!doctype html><HEAD lang=\"en\"><style>X</style><body>"
        );
        assert_eq!(
            themed("<header>é</header>"),
            "<style>X</style><header>é</header>"
        );
    }

    #[test]
    fn canvases_are_named_by_hash_and_old_ones_pruned() {
        let dir = std::env::temp_dir().join(format!("xade-canvas-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let aged = |name: &str, days: u64| {
            let path = dir.join(name);
            let file = std::fs::File::create(&path).unwrap();
            let at = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
            file.set_modified(at).unwrap();
            path
        };
        let (stale, fresh, other) = (aged("a.html", 8), aged("b.html", 6), aged("c.txt", 8));
        let path = write_canvas(&dir, 0xab, "page").unwrap();
        assert_eq!(path, dir.join("00000000000000ab.html"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "page");
        assert!(!stale.exists() && fresh.exists() && other.exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_canvas_opens_once_at_a_time_and_stops_saying_opened() {
        let canvases = Canvases::default();
        canvases.open("t", "<p>", 1);
        canvases.open("t", "<p>", 1);
        assert_eq!(canvases.status(1), Some(Status::Opening));
        assert_eq!(canvases.take_jobs().len(), 1);
        canvases.finished(1, true);
        assert!(matches!(canvases.status(1), Some(Status::Opened(_))));
        let long_ago = Instant::now().checked_sub(OPENED_FOR).unwrap();
        canvases
            .inner
            .borrow_mut()
            .status
            .insert(1, Status::Opened(long_ago));
        assert_eq!(canvases.status(1), None);
        canvases.open("t", "<p>", 1);
        canvases.finished(1, false);
        assert_eq!(canvases.status(1), None);
    }

    #[test]
    fn web_pages_are_told_by_their_extension_and_missing_ones_say_so() {
        assert!(is_html(Path::new("a.HTML")) && is_html(Path::new("/b.htm")));
        assert!(!is_html(Path::new("a.rs")) && !is_html(Path::new("html")));
        let done = Job::File("/no/such.html".into()).run();
        assert!(done.hash.is_none() && done.result.unwrap_err().contains("not a file"));
    }
}
