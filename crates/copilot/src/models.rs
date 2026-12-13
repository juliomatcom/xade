//! The model catalog and the one-shot `copilot --version` run.
//!
//! Copilot has no `models` subcommand: its models are the `model` select of the `configOptions`
//! that `session/new` answers, and each model's effort levels are the `thought_level` select
//! advertised while it is current. A Free account advertises neither, so the catalog then falls
//! back to the single `auto` entry (`--model auto` is the CLI's own default routing).

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;
use xade_core::proc::LeadGroup;
use xade_core::{Effort, ModelOption};

/// Id of the fallback model when none is advertised; the process never sets it (the CLI chooses).
pub const AUTO: &str = "auto";

/// Config option ids an effort select may carry when it has no `category` (ACP names the
/// category `thought_level`; Copilot's own setting is `effortLevel`).
const EFFORT_IDS: [&str; 5] = [
    "thought_level",
    "reasoning_effort",
    "reasoningEffort",
    "effortLevel",
    "effort",
];

pub fn fallback() -> Vec<ModelOption> {
    vec![ModelOption {
        id: AUTO.into(),
        label: "Auto".into(),
        description: String::new(),
        effort_levels: Vec::new(),
    }]
}

/// What Copilot advertised: empty when it offered no `model` option (Free plan, or not read yet).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub models: Vec<ModelOption>,
    /// The `currentValue` of the `model` option a fresh session opened with.
    pub default_model: Option<String>,
}

impl Catalog {
    /// The catalog of one `configOptions` array: every advertised model, with effort levels only
    /// for the current one (the levels depend on the model). `None` without a `model` option.
    pub fn from_options(options: &Value) -> Option<Self> {
        let opt = model_option(options)?;
        let current = opt.get("currentValue").and_then(Value::as_str);
        let levels = effort_levels(options);
        let mut models: Vec<ModelOption> = Vec::new();
        for (id, label, description) in select_values(opt) {
            if models.iter().any(|m| m.id == id) {
                continue;
            }
            models.push(ModelOption {
                effort_levels: if Some(id.as_str()) == current {
                    levels.clone()
                } else {
                    Vec::new()
                },
                label: if label.is_empty() { id.clone() } else { label },
                id,
                description,
            });
        }
        if models.is_empty() {
            return None;
        }
        Some(Self {
            default_model: current.map(String::from),
            models,
        })
    }

    /// Takes a live session's `configOptions` in: the advertised list replaces the models (a
    /// model already known keeps its effort levels), the current model's levels are refreshed,
    /// and the default stays the one a fresh session opened with. No `model` option: unchanged.
    pub fn absorb(&mut self, options: &Value) {
        let Some(mut seen) = Self::from_options(options) else {
            return;
        };
        let current = seen.default_model.clone();
        for m in &mut seen.models {
            if Some(&m.id) != current.as_ref() {
                if let Some(old) = self.models.iter().find(|o| o.id == m.id) {
                    m.effort_levels = old.effort_levels.clone();
                }
            }
        }
        self.models = seen.models;
        if self
            .default_model
            .as_ref()
            .is_none_or(|d| !self.models.iter().any(|m| &m.id == d))
        {
            self.default_model = current;
        }
    }

    /// Takes a probe's catalog in: its list and default replace ours, but a model it could not
    /// read levels for (refused, or the budget ran out) keeps the levels already known.
    pub fn merge_probe(&mut self, mut found: Catalog) {
        for m in &mut found.models {
            if m.effort_levels.is_empty() {
                if let Some(old) = self.models.iter().find(|o| o.id == m.id) {
                    m.effort_levels = old.effort_levels.clone();
                }
            }
        }
        *self = found;
    }

    /// Sets `model`'s effort levels from the `configOptions` answered while it was current.
    pub fn set_levels(&mut self, model: &str, options: &Value) {
        if let Some(m) = self.models.iter_mut().find(|m| m.id == model) {
            m.effort_levels = effort_levels(options);
        }
    }
}

/// The `model` select: id `model`, or category `model`.
pub fn model_option(options: &Value) -> Option<&Value> {
    find_option(options, |o| {
        o.get("id").and_then(Value::as_str) == Some("model")
            || o.get("category").and_then(Value::as_str) == Some("model")
    })
}

/// The effort select: category `thought_level`, or one of the known effort ids.
pub fn effort_option(options: &Value) -> Option<&Value> {
    find_option(options, |o| {
        o.get("category").and_then(Value::as_str) == Some("thought_level")
            || o.get("id")
                .and_then(Value::as_str)
                .is_some_and(|id| EFFORT_IDS.contains(&id))
    })
}

fn find_option(options: &Value, pred: impl Fn(&Value) -> bool) -> Option<&Value> {
    options.as_array()?.iter().find(|o| pred(o))
}

/// A select option's `id`.
pub fn option_id(opt: &Value) -> Option<&str> {
    opt.get("id").and_then(Value::as_str)
}

/// `(value, name, description)` of every choice of a select, groups flattened (ACP allows
/// `options` to be a list of `{group, name, options}`).
pub fn select_values(opt: &Value) -> Vec<(String, String, String)> {
    fn walk(items: &[Value], out: &mut Vec<(String, String, String)>) {
        for item in items {
            if let Some(value) = item.get("value").and_then(Value::as_str) {
                let text = |k: &str| {
                    item.get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                out.push((value.to_string(), text("name"), text("description")));
            } else if let Some(inner) = item.get("options").and_then(Value::as_array) {
                walk(inner, out);
            }
        }
    }
    let mut out = Vec::new();
    if let Some(items) = opt.get("options").and_then(Value::as_array) {
        walk(items, &mut out);
    }
    out
}

/// The Xade Code levels the effort select offers, low to max (`none` and `minimal` have no Xade Code level).
pub fn effort_levels(options: &Value) -> Vec<Effort> {
    let Some(opt) = effort_option(options) else {
        return Vec::new();
    };
    let offered: Vec<String> = select_values(opt).into_iter().map(|v| v.0).collect();
    [
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::XHigh,
        Effort::Max,
    ]
    .into_iter()
    .filter(|e| {
        e.cli_value()
            .is_some_and(|v| offered.iter().any(|o| o == v))
    })
    .collect()
}

/// `GitHub Copilot CLI 1.0.121.` -> `1.0.121` (the banner ends in a full stop).
pub fn parse_version(stdout: &str) -> Option<String> {
    xade_core::proc::parse_cli_version(stdout).map(|v| v.trim_end_matches('.').to_string())
}

/// Outcome of one `copilot <args>` run.
#[derive(Debug)]
pub enum Fetch {
    Done {
        success: bool,
        stdout: String,
        stderr: String,
    },
    TimedOut,
    SpawnFailed(String),
}

/// Runs `copilot <args>` from `/` with stdin closed and a deadline. The child leads its own
/// process group so a timeout kills it along with anything it started.
pub fn run_copilot(binary: &Path, args: &[&str], timeout: Duration) -> Fetch {
    // Copilot reads project config from its cwd; ours is arbitrary.
    let mut child = match Command::new(binary)
        .args(args)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .lead_group()
        .spawn()
    {
        Ok(c) => c,
        Err(e) => return Fetch::SpawnFailed(e.to_string()),
    };
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    };
    let out = drain(child.stdout.take().map(|p| Box::new(p) as _));
    let err = drain(child.stderr.take().map(|p| Box::new(p) as _));

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            Ok(None) | Err(_) => {
                xade_core::proc::kill_group(child.id(), true);
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let stdout = out.join().unwrap_or_default();
    let stderr = err.join().unwrap_or_default();
    match status {
        Some(st) => Fetch::Done {
            success: st.success(),
            stdout,
            stderr,
        },
        None => Fetch::TimedOut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use serde_json::json;

    #[test]
    fn the_fallback_is_auto_only() {
        let m = fallback();
        assert_eq!(m.len(), 1);
        assert_eq!((m[0].id.as_str(), m[0].label.as_str()), ("auto", "Auto"));
        assert!(m[0].effort_levels.is_empty());
    }

    /// The Free-tier `configOptions` recorded on 1.0.124: `mode` and `allow_all` only.
    fn free() -> Value {
        json!([
            {"type": "select", "id": "mode", "category": "mode", "currentValue": "x#agent",
             "options": [{"value": "x#agent", "name": "Agent"}]},
            {"type": "select", "id": "allow_all", "category": "permissions", "currentValue": "off",
             "options": [{"value": "off", "name": "Manual"}]},
        ])
    }

    fn paid(current: &str, efforts: &[&str]) -> Value {
        let mut o = free();
        let a = o.as_array_mut().expect("array");
        a.push(
            json!({"type": "select", "id": "model", "category": "model", "currentValue": current,
            "options": [
                {"value": "auto", "name": "Auto", "description": "Copilot picks"},
                {"group": "anthropic", "name": "Anthropic", "options": [
                    {"value": "claude-sonnet-5.5", "name": "Claude Sonnet 5.5"}]},
                {"value": "gpt-6", "name": ""},
            ]}),
        );
        if !efforts.is_empty() {
            let choices: Vec<Value> = efforts
                .iter()
                .map(|e| json!({"value": e, "name": e}))
                .collect();
            a.push(
                json!({"type": "select", "id": "reasoning_effort", "category": "thought_level",
                "currentValue": efforts[0], "options": choices}),
            );
        }
        o
    }

    #[test]
    fn a_free_plan_advertises_no_catalog() {
        assert_eq!(Catalog::from_options(&free()), None);
        assert_eq!(Catalog::from_options(&Value::Null), None);
        assert!(effort_levels(&free()).is_empty());
    }

    #[test]
    fn every_advertised_model_is_listed_with_the_current_ones_efforts() {
        let c = Catalog::from_options(&paid(
            "claude-sonnet-5.5",
            &[
                "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
            ],
        ))
        .expect("catalog");
        assert_eq!(c.default_model.as_deref(), Some("claude-sonnet-5.5"));
        let ids: Vec<_> = c.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            ["auto", "claude-sonnet-5.5", "gpt-6"],
            "groups are flattened"
        );
        assert_eq!(c.models[0].description, "Copilot picks");
        assert_eq!(
            c.models[2].label, "gpt-6",
            "an empty name falls back to the id"
        );
        assert_eq!(
            c.models[1].effort_levels,
            [
                Effort::Low,
                Effort::Medium,
                Effort::High,
                Effort::XHigh,
                Effort::Max
            ],
            "none, minimal and unknown levels are dropped"
        );
        assert!(
            c.models[0].effort_levels.is_empty(),
            "only the current model's levels are known"
        );
    }

    #[test]
    fn the_effort_select_is_found_by_category_or_known_id() {
        let by_id = json!([{"id": "effortLevel", "options": [{"value": "high"}]}]);
        assert_eq!(effort_levels(&by_id), [Effort::High]);
        let other =
            json!([{"id": "contextTier", "category": "other", "options": [{"value": "high"}]}]);
        assert!(
            effort_levels(&other).is_empty(),
            "the context tier is not an effort"
        );
    }

    #[test]
    fn a_probe_keeps_levels_it_could_not_read() {
        let mut c = Catalog::from_options(&paid("auto", &[])).expect("catalog");
        c.set_levels("gpt-6", &paid("gpt-6", &["low", "high"]));
        // A later probe reached Sonnet but not gpt-6.
        let found =
            Catalog::from_options(&paid("claude-sonnet-5.5", &["medium"])).expect("catalog");
        c.merge_probe(found);
        assert_eq!(c.default_model.as_deref(), Some("claude-sonnet-5.5"));
        assert_eq!(c.models[1].effort_levels, [Effort::Medium]);
        assert_eq!(c.models[2].effort_levels, [Effort::Low, Effort::High]);
    }

    #[test]
    fn set_levels_fills_one_model() {
        let mut c = Catalog::from_options(&paid("auto", &[])).expect("catalog");
        c.set_levels("gpt-6", &paid("gpt-6", &["low", "high"]));
        c.set_levels("missing", &paid("gpt-6", &["low"]));
        assert_eq!(c.models[2].effort_levels, [Effort::Low, Effort::High]);
        assert!(c.models[0].effort_levels.is_empty());
    }

    #[test]
    fn a_live_session_refreshes_the_list_and_keeps_the_known_levels() {
        let mut c = Catalog::from_options(&paid("auto", &[])).expect("catalog");
        c.set_levels("gpt-6", &paid("gpt-6", &["low", "high"]));
        // The live session is on Sonnet with medium only; gpt-6 keeps what the probe saw.
        c.absorb(&paid("claude-sonnet-5.5", &["medium"]));
        assert_eq!(c.models[1].effort_levels, [Effort::Medium]);
        assert_eq!(c.models[2].effort_levels, [Effort::Low, Effort::High]);
        assert_eq!(
            c.default_model.as_deref(),
            Some("auto"),
            "the fresh-session default stays"
        );
        // A Free answer changes nothing.
        let before = c.clone();
        c.absorb(&free());
        assert_eq!(c, before);
        // An empty catalog takes the live list and its current model as the default.
        let mut empty = Catalog::default();
        empty.absorb(&paid("gpt-6", &["low"]));
        assert_eq!(empty.default_model.as_deref(), Some("gpt-6"));
        assert_eq!(empty.models.len(), 3);
    }

    #[test]
    fn the_banner_version_loses_its_trailing_full_stop() {
        // Recorded on 1.0.121.
        assert_eq!(
            parse_version("GitHub Copilot CLI 1.0.121.\n"),
            Some("1.0.121".into())
        );
        assert_eq!(
            parse_version(
                "GitHub Copilot CLI 1.0.121.\nRun 'copilot update' to check for updates.\n"
            ),
            Some("1.0.121".into())
        );
        assert_eq!(parse_version("copilot v2.3.4"), Some("2.3.4".into()));
        assert_eq!(parse_version("no version here"), None);
    }
}
