//! Reading the `configOptions` an ACP agent advertises.

use serde_json::Value;

/// `(currentValue, values)` of the config option `id` in a `configOptions` array.
pub fn config_option<'a>(options: &'a Value, id: &str) -> (Option<&'a str>, Vec<&'a str>) {
    let Some(opt) = options.as_array().and_then(|a| {
        a.iter()
            .find(|o| o.get("id").and_then(Value::as_str) == Some(id))
    }) else {
        return (None, vec![]);
    };
    let current = opt.get("currentValue").and_then(Value::as_str);
    let values = opt
        .get("options")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|o| o.get("value").and_then(Value::as_str))
                .collect()
        })
        .unwrap_or_default();
    (current, values)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn config_option_reads_current_and_values() {
        let o = json!([
            {"id": "model", "currentValue": "m1", "options": [{"value": "m1"}, {"value": "m2"}]},
            {"id": "thought_level", "currentValue": "high", "options": [{"value": "low"}, {"value": "high"}]},
        ]);
        assert_eq!(config_option(&o, "model"), (Some("m1"), vec!["m1", "m2"]));
        assert_eq!(
            config_option(&o, "thought_level"),
            (Some("high"), vec!["low", "high"])
        );
        assert_eq!(config_option(&o, "mode"), (None, vec![]));
        assert_eq!(config_option(&Value::Null, "model"), (None, vec![]));
    }
}
