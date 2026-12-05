//! Answering `session/request_permission`: parse the offered options and pick one.

use serde_json::{json, Value};

use crate::rpc;

/// One option of a permission request: its id and its kind (`allow_once`, `reject_always`, ...).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermOption {
    pub id: String,
    pub kind: String,
}

pub fn parse_options(params: &Value) -> Vec<PermOption> {
    params
        .get("options")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|o| {
                    Some(PermOption {
                        id: o.get("optionId")?.as_str()?.to_string(),
                        kind: o.get("kind").and_then(Value::as_str)?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The `outcome` for a permission request: allow picks `allow_once`, then (if `standing`)
/// `allow_always`, then any `allow*`; deny picks `reject_once`, then (if `standing`)
/// `reject_always`, then any `reject*`; none fitting is `cancelled`. A provider that never wants
/// to save a standing approval while it can avoid it passes `standing = false`.
pub fn choose_outcome(options: &[PermOption], allow: bool, standing: bool) -> Value {
    let (prefix, order): (&str, &[&str]) = match (allow, standing) {
        (true, true) => ("allow", &["allow_once", "allow_always"]),
        (true, false) => ("allow", &["allow_once"]),
        (false, true) => ("reject", &["reject_once", "reject_always"]),
        (false, false) => ("reject", &["reject_once"]),
    };
    let pick = order
        .iter()
        .find_map(|kind| options.iter().find(|o| o.kind == *kind))
        .or_else(|| options.iter().find(|o| o.kind.starts_with(prefix)));
    match pick {
        Some(o) => json!({"outcome": {"outcome": "selected", "optionId": o.id}}),
        None => cancelled(),
    }
}

pub fn cancelled() -> Value {
    json!({"outcome": {"outcome": "cancelled"}})
}

/// The reply line to a permission request. `id` is the request's original JSON value, so a string
/// id stays a string.
pub fn permission_reply(id: &Value, options: &[PermOption], allow: bool, standing: bool) -> String {
    rpc::response_ok(id, choose_outcome(options, allow, standing))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn opts(list: &[(&str, &str)]) -> Vec<PermOption> {
        list.iter()
            .map(|(id, kind)| PermOption {
                id: (*id).into(),
                kind: (*kind).into(),
            })
            .collect()
    }

    fn chosen(o: &Value) -> Option<&str> {
        o.pointer("/outcome/optionId").and_then(Value::as_str)
    }

    #[test]
    fn allow_prefers_once_then_always_then_any_allow() {
        let both = opts(&[
            ("a", "allow_always"),
            ("o", "allow_once"),
            ("d", "reject_once"),
        ]);
        assert_eq!(chosen(&choose_outcome(&both, true, true)), Some("o"));
        let always = opts(&[("d", "reject_once"), ("a", "allow_always")]);
        assert_eq!(chosen(&choose_outcome(&always, true, true)), Some("a"));
        let other = opts(&[("d", "reject_once"), ("x", "allow_for_session")]);
        assert_eq!(chosen(&choose_outcome(&other, true, true)), Some("x"));
    }

    #[test]
    fn deny_prefers_once_then_always_then_any_reject() {
        let list = opts(&[
            ("a", "allow_once"),
            ("r", "reject_always"),
            ("d", "reject_once"),
        ]);
        assert_eq!(chosen(&choose_outcome(&list, false, true)), Some("d"));
        let always = opts(&[("a", "allow_once"), ("r", "reject_always")]);
        assert_eq!(chosen(&choose_outcome(&always, false, true)), Some("r"));
        let other = opts(&[("a", "allow_once"), ("x", "reject_forever")]);
        assert_eq!(chosen(&choose_outcome(&other, false, true)), Some("x"));
    }

    #[test]
    fn without_standing_the_always_kinds_are_only_a_last_resort() {
        let offered = opts(&[
            ("once", "allow_once"),
            ("always", "allow_always"),
            ("reject", "reject_once"),
        ]);
        assert_eq!(chosen(&choose_outcome(&offered, true, false)), Some("once"));
        assert_eq!(
            chosen(&choose_outcome(&offered, false, false)),
            Some("reject")
        );
        let reordered = opts(&[("a", "allow_always"), ("o", "allow_once")]);
        assert_eq!(chosen(&choose_outcome(&reordered, true, false)), Some("o"));
        // Without a once option, the first allow* or reject* option is taken.
        let always = opts(&[("a", "allow_always"), ("r", "reject_always")]);
        assert_eq!(chosen(&choose_outcome(&always, true, false)), Some("a"));
        assert_eq!(chosen(&choose_outcome(&always, false, false)), Some("r"));
        let two = opts(&[("s", "allow_for_session"), ("a", "allow_always")]);
        assert_eq!(chosen(&choose_outcome(&two, true, false)), Some("s"));
        assert_eq!(chosen(&choose_outcome(&two, true, true)), Some("a"));
    }

    #[test]
    fn no_fitting_option_is_cancelled() {
        let only_allow = opts(&[("a", "allow_once")]);
        for standing in [true, false] {
            assert_eq!(choose_outcome(&only_allow, false, standing), cancelled());
            assert_eq!(choose_outcome(&[], true, standing), cancelled());
        }
    }

    #[test]
    fn options_parse_from_the_request_and_skip_malformed_ones() {
        let p = json!({"options": [
            {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
            {"name": "no id", "kind": "allow_once"},
            {"optionId": "deny", "kind": "reject_once"},
        ]});
        assert_eq!(
            parse_options(&p),
            opts(&[("allow", "allow_once"), ("deny", "reject_once")])
        );
        assert!(parse_options(&json!({})).is_empty());
    }

    #[test]
    fn permission_replies_keep_the_request_id_type() {
        let o = opts(&[("allow", "allow_once"), ("deny", "reject_once")]);
        for standing in [true, false] {
            for id in [json!("1"), json!(42)] {
                let v: Value =
                    serde_json::from_str(&permission_reply(&id, &o, true, standing)).expect("json");
                assert_eq!(v["id"], id);
                assert_eq!(v["result"]["outcome"]["outcome"], "selected");
                assert_eq!(v["result"]["outcome"]["optionId"], "allow");
            }
            let v: Value =
                serde_json::from_str(&permission_reply(&json!("7"), &o, false, standing))
                    .expect("json");
            assert_eq!(v["result"]["outcome"]["optionId"], "deny");
        }
    }
}
