//! The one `computer` tool: its schema and the eight actions. Kept compact: small local models
//! pay for every token of it.

use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) const NAME: &str = "computer";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum Action {
    Observe {
        #[serde(default)]
        screenshot: bool,
        app: Option<String>,
    },
    FocusWindow {
        app: Option<String>,
        title: Option<String>,
    },
    Click {
        mark: Option<u64>,
        x: Option<f64>,
        y: Option<f64>,
        #[serde(default)]
        button: Button,
        #[serde(default)]
        double: bool,
    },
    Drag {
        from_mark: Option<u64>,
        from_x: Option<f64>,
        from_y: Option<f64>,
        to_mark: Option<u64>,
        to_x: Option<f64>,
        to_y: Option<f64>,
    },
    Scroll {
        mark: Option<u64>,
        x: Option<f64>,
        y: Option<f64>,
        #[serde(default)]
        dx: i64,
        #[serde(default)]
        dy: i64,
    },
    Type {
        text: String,
        mark: Option<u64>,
    },
    Key {
        combo: String,
    },
    Wait {
        ms: u64,
    },
}

/// Where an action lands: an element of the last `observe`, or a screenshot pixel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Locator {
    Mark(u64),
    Point(f64, f64),
}

pub(crate) fn locator(
    mark: Option<u64>,
    x: Option<f64>,
    y: Option<f64>,
) -> Result<Option<Locator>, String> {
    match (mark, x, y) {
        (Some(mark), None, None) => Ok(Some(Locator::Mark(mark))),
        (None, Some(x), Some(y)) => Ok(Some(Locator::Point(x, y))),
        (None, None, None) => Ok(None),
        _ => Err("give either a mark, or both x and y".into()),
    }
}

/// `cmd+shift+l` as modifiers and the key, in the driver's names.
pub(crate) fn parse_combo(combo: &str) -> Result<(Vec<String>, String), String> {
    let name = |part: &str| -> String {
        let part = part.trim().to_lowercase();
        match part.as_str() {
            "enter" => "return",
            "esc" => "escape",
            "backspace" => "delete",
            "command" | "meta" | "super" => "cmd",
            "control" => "ctrl",
            "alt" | "opt" => "option",
            "arrowup" => "up",
            "arrowdown" => "down",
            "arrowleft" => "left",
            "arrowright" => "right",
            other => other,
        }
        .to_string()
    };
    let mut parts: Vec<String> = combo.split('+').map(name).collect();
    if parts.iter().any(String::is_empty) {
        return Err(format!("not a key combination: {combo}"));
    }
    let key = parts.pop().unwrap_or_default();
    Ok((parts, key))
}

pub(crate) fn definition() -> Value {
    let integer = json!({"type": "integer"});
    let number = json!({"type": "number"});
    let string = json!({"type": "string"});
    let boolean = json!({"type": "boolean"});
    json!({
        "name": NAME,
        "description": "Control apps on the user's computer (never Xade Code itself). Start with \
            observe: it lists windows and the numbered elements of one window. Act on a mark; \
            use x,y (pixels of the last screenshot) only for things with no mark. Marks go \
            stale after any action: observe again to check the result.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "action": {"type": "string", "enum": [
                    "observe", "focus_window", "click", "drag", "scroll", "type", "key", "wait"
                ]},
                "screenshot": boolean,
                "app": string,
                "title": string,
                "mark": integer,
                "x": number,
                "y": number,
                "button": {"type": "string", "enum": ["left", "right", "middle"]},
                "double": boolean,
                "from_mark": integer,
                "from_x": number,
                "from_y": number,
                "to_mark": integer,
                "to_x": number,
                "to_y": number,
                "dx": {"type": "integer", "description": "scroll notches, right is positive"},
                "dy": {"type": "integer", "description": "scroll notches, down is positive"},
                "text": string,
                "combo": {"type": "string", "description": "e.g. cmd+l, enter, tab"},
                "ms": {"type": "integer", "description": "at most 5000"}
            },
            "required": ["action"]
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_action_in_the_schema_parses() {
        let schema = definition();
        let actions = schema["inputSchema"]["properties"]["action"]["enum"]
            .as_array()
            .unwrap();
        assert_eq!(actions.len(), 8);
        for action in actions {
            let args = json!({"action": action, "text": "t", "combo": "a", "ms": 1});
            serde_json::from_value::<Action>(args).unwrap();
        }
    }

    /// `xade-core` knows these calls by shape when a CLI does not name the server.
    #[test]
    fn core_recognizes_every_action_and_parameter() {
        let schema = definition();
        let properties = &schema["inputSchema"]["properties"];
        for action in properties["action"]["enum"].as_array().unwrap() {
            for name in properties.as_object().unwrap().keys() {
                let mut call = json!({"action": action});
                if name != "action" {
                    call[name] = json!(1);
                }
                let call = call.to_string();
                assert!(
                    xade_core::computer::is_computer_call("tool", &call, true),
                    "{call}"
                );
            }
        }
    }

    #[test]
    fn a_locator_is_a_mark_or_a_full_point() {
        assert_eq!(locator(Some(1), None, None), Ok(Some(Locator::Mark(1))));
        assert_eq!(
            locator(None, Some(1.0), Some(2.0)),
            Ok(Some(Locator::Point(1.0, 2.0)))
        );
        assert_eq!(locator(None, None, None), Ok(None));
        assert!(locator(Some(1), Some(1.0), Some(1.0)).is_err());
        assert!(locator(None, Some(1.0), None).is_err());
    }

    #[test]
    fn combos_use_the_drivers_key_names() {
        assert_eq!(
            parse_combo("Command+Shift+L").unwrap(),
            (vec!["cmd".into(), "shift".into()], "l".into())
        );
        assert_eq!(parse_combo("Enter").unwrap(), (vec![], "return".into()));
        assert!(parse_combo("cmd+").is_err());
        assert!(parse_combo("").is_err());
    }
}
