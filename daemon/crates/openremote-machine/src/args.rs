use serde_json::Value;

/// Reads arguments the way agents send them: known aliases, numbers and
/// booleans as strings, null as absent. Errors are text for the agent.
pub(crate) struct Args<'a> {
    value: &'a Value,
}

impl<'a> Args<'a> {
    pub fn new(value: &'a Value) -> Self {
        Self { value }
    }

    /// The first of `names` that is present and not null, with its name.
    pub fn raw<'n>(&self, names: &[&'n str]) -> Option<(&'n str, &'a Value)> {
        names.iter().find_map(|name| {
            let value = self.value.get(*name)?;
            (!value.is_null()).then_some((*name, value))
        })
    }

    /// The first of `names` that is present, as text.
    pub fn text(&self, names: &[&str]) -> Option<String> {
        match self.raw(names)?.1 {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            Value::Bool(flag) => Some(flag.to_string()),
            _ => None,
        }
    }

    pub fn need_text(&self, names: &[&str]) -> Result<String, String> {
        if let Some(text) = self.text(names) {
            return Ok(text);
        }
        Err(match self.raw(names) {
            Some((name, _)) => format!("`{name}` must be text."),
            None => format!(
                "`{}` is missing. Call again with it set.",
                names.first().copied().unwrap_or_default()
            ),
        })
    }

    pub fn number(&self, names: &[&str]) -> Result<Option<u64>, String> {
        let Some((name, value)) = self.raw(names) else {
            return Ok(None);
        };
        let parsed = match value {
            Value::Number(number) => number.as_u64().or_else(|| whole(number.as_f64()?)),
            Value::String(text) if text.trim().is_empty() => return Ok(None),
            Value::String(text) => {
                let text = text.trim();
                text.parse()
                    .ok()
                    .or_else(|| whole(text.parse::<f64>().ok()?))
            }
            _ => None,
        };
        match parsed {
            Some(number) => Ok(Some(number)),
            None => Err(format!(
                "`{name}` must be a whole number, 0 or more, not {value}."
            )),
        }
    }

    pub fn flag(&self, names: &[&str]) -> Result<Option<bool>, String> {
        let Some((name, value)) = self.raw(names) else {
            return Ok(None);
        };
        let parsed = match value {
            Value::Bool(flag) => Some(*flag),
            Value::Number(number) => match number.as_f64() {
                Some(0.0) => Some(false),
                Some(1.0) => Some(true),
                _ => None,
            },
            Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
                "" => return Ok(None),
                "true" | "yes" | "on" | "1" => Some(true),
                "false" | "no" | "off" | "0" => Some(false),
                _ => None,
            },
            _ => None,
        };
        match parsed {
            Some(flag) => Ok(Some(flag)),
            None => Err(format!("`{name}` must be true or false, not {value}.")),
        }
    }
}

fn whole(number: f64) -> Option<u64> {
    // Past 2^53 a float no longer names one whole number.
    let exact = number.fract() == 0.0 && (0.0..=9_007_199_254_740_992.0).contains(&number);
    exact.then_some(number as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn aliases_fall_through_nulls() {
        let value = json!({ "file_path": null, "path": "a.txt", "n": 5 });
        let args = Args::new(&value);
        assert_eq!(args.text(&["file_path", "path"]).as_deref(), Some("a.txt"));
        assert_eq!(args.text(&["n"]).as_deref(), Some("5"));
        assert_eq!(args.text(&["file_path"]), None);
        assert!(
            args.need_text(&["file_path"])
                .unwrap_err()
                .contains("`file_path` is missing")
        );
    }

    #[test]
    fn wrong_kinds_are_named() {
        let value = json!({ "content": { "a": 1 }, "offset": "ten", "limit": -1, "-i": "maybe" });
        let args = Args::new(&value);
        assert!(
            args.need_text(&["content"])
                .unwrap_err()
                .contains("must be text")
        );
        assert!(args.number(&["offset"]).unwrap_err().contains("`offset`"));
        assert!(args.number(&["limit"]).unwrap_err().contains("-1"));
        assert!(args.flag(&["-i"]).unwrap_err().contains("true or false"));
    }

    #[test]
    fn numbers_and_flags_come_in_any_form() {
        let value = json!({ "a": 10, "b": " 10 ", "c": 10.0, "d": "10.0", "e": "", "f": 1.5,
            "t": "True", "n": "0", "one": 1, "off": false });
        let args = Args::new(&value);
        for name in ["a", "b", "c", "d"] {
            assert_eq!(args.number(&[name]), Ok(Some(10)), "{name}");
        }
        assert_eq!(args.number(&["e"]), Ok(None));
        assert_eq!(args.number(&["missing"]), Ok(None));
        assert!(args.number(&["f"]).is_err());
        assert_eq!(args.flag(&["t"]), Ok(Some(true)));
        assert_eq!(args.flag(&["n"]), Ok(Some(false)));
        assert_eq!(args.flag(&["one"]), Ok(Some(true)));
        assert_eq!(args.flag(&["off"]), Ok(Some(false)));
        assert_eq!(args.flag(&["missing"]), Ok(None));
    }

    #[test]
    fn arguments_that_are_not_an_object_hold_nothing() {
        let value = json!("oops");
        assert_eq!(Args::new(&value).text(&["path"]), None);
    }
}
