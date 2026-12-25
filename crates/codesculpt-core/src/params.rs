//! Customizer parameters. A script declares one with `width = param("width", 60, min=40, max=120)`;
//! callers change it without editing the script (CLI `--set width=80`, MCP eval `params`, the WASM
//! session's `set_params`, the sliders of a customizer page). An evaluation reports what it
//! declared in [`crate::Observation::params`] and on one `params:` line of the observation text.
//!
//! The kind of a parameter follows from its default: a number (slider when `min` and `max` are
//! both given), `true`/`false` (checkbox), a string (text field), or a list of `choices` (menu).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A parameter value: what a script declares as default and what an override supplies.
/// In JSON it is the plain value (`80`, `true`, `"BEN"`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Bool(bool),
    Num(f64),
    Text(String),
}

impl ParamValue {
    /// The value as a number: numbers, and text that reads as one (`--set width=80`).
    pub fn to_num(&self) -> Option<f64> {
        match self {
            Self::Num(n) => Some(*n),
            Self::Text(s) => s.trim().parse::<f64>().ok(),
            Self::Bool(_) => None,
        }
        .filter(|n| n.is_finite())
    }

    /// The value as a switch: booleans, 0/1, and `true|false|yes|no|on|off` in any case.
    pub fn to_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Num(n) if *n == 0.0 || *n == 1.0 => Some(*n == 1.0),
            Self::Num(_) => None,
            Self::Text(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" | "on" => Some(true),
                "false" | "0" | "no" | "off" => Some(false),
                _ => None,
            },
        }
    }

    /// The value as text (numbers as they print: `80`, `2.5`).
    pub fn to_text(&self) -> String {
        match self {
            Self::Bool(b) => b.to_string(),
            Self::Num(n) => fmt_num(*n),
            Self::Text(s) => s.clone(),
        }
    }

    /// As written in a `params:` line: numbers and switches bare, text quoted.
    fn show(&self, quote: bool) -> String {
        match self {
            Self::Text(s) if quote => format!("{s:?}"),
            other => other.to_text(),
        }
    }
}

/// A number the way the observation prints it: `60`, `2.5`, never `-0`.
fn fmt_num(n: f64) -> String {
    if n == 0.0 {
        "0".into()
    } else {
        n.to_string()
    }
}

/// One declared parameter, as an evaluation reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    /// The value the script ran with (the default, or the override after clamping).
    pub value: ParamValue,
    /// The script's default, present only when an override changed the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<ParamValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<ParamValue>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

impl Param {
    /// The script's default: `default` when an override changed the value, else `value`.
    pub fn default_value(&self) -> &ParamValue {
        self.default.as_ref().unwrap_or(&self.value)
    }

    /// `width=60 [40..120]`, `style=round {round,square}`, `name="ADA"`, `hollow=true`.
    pub fn summary(&self) -> String {
        let mut s = format!("{}={}", self.name, self.value.show(self.choices.is_empty()));
        match (self.min, self.max) {
            (None, None) => {}
            (lo, hi) => s.push_str(&format!(
                " [{}..{}]",
                lo.map(fmt_num).unwrap_or_default(),
                hi.map(fmt_num).unwrap_or_default()
            )),
        }
        if !self.choices.is_empty() {
            let list: Vec<String> = self.choices.iter().map(ParamValue::to_text).collect();
            s.push_str(&format!(" {{{}}}", list.join(",")));
        }
        s
    }
}

/// The one observation line for the parameters an evaluation declared:
/// `params: width=60 [40..120], style=round {round,square}`.
pub fn params_line(params: &[Param]) -> String {
    let items: Vec<String> = params.iter().map(Param::summary).collect();
    format!("params: {}", items.join(", "))
}

/// Parameter state of a scene: the overrides callers set before an evaluation, and what the
/// last successful CodeSculpt-Pipe evaluation declared.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParamState {
    /// Values used instead of the script's defaults, by parameter name.
    pub overrides: BTreeMap<String, ParamValue>,
    /// The parameters of the last successful evaluation, in declaration order.
    pub declared: Vec<Param>,
}

/// Longest parameter name accepted (it appears in URLs and on the command line).
pub const MAX_NAME_LEN: usize = 64;

/// A parameter name is an identifier: a letter or `_`, then letters, digits or `_`.
pub fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name.len() <= MAX_NAME_LEN
}

/// Read one `--set NAME=VALUE`. The value stays text; the declaration decides how it is read.
pub fn parse_assignment(arg: &str) -> Result<(String, ParamValue), String> {
    let (name, value) = arg
        .split_once('=')
        .ok_or_else(|| format!("expected NAME=VALUE, got '{arg}'"))?;
    let name = name.trim();
    if !valid_name(name) {
        return Err(format!("'{name}' is not a parameter name (letters, digits and _, starting with a letter)"));
    }
    Ok((name.to_string(), ParamValue::Text(value.to_string())))
}

/// Overrides from a JSON object (`{"width": 80, "name": "BEN", "hollow": true}`).
pub fn overrides_from_json(v: &serde_json::Value) -> Result<BTreeMap<String, ParamValue>, String> {
    let obj = v
        .as_object()
        .ok_or_else(|| format!("params must be an object of name: value, got {v}"))?;
    let mut out = BTreeMap::new();
    for (name, value) in obj {
        if !valid_name(name) {
            return Err(format!("'{name}' is not a parameter name"));
        }
        let pv = match value {
            serde_json::Value::Bool(b) => ParamValue::Bool(*b),
            serde_json::Value::Number(n) => ParamValue::Num(
                n.as_f64().ok_or_else(|| format!("param '{name}': {n} is not a number"))?,
            ),
            serde_json::Value::String(s) => ParamValue::Text(s.clone()),
            other => return Err(format!("param '{name}': expected a number, string or boolean, got {other}")),
        };
        out.insert(name.clone(), pv);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(name: &str, v: f64) -> Param {
        Param {
            name: name.into(),
            value: ParamValue::Num(v),
            default: None,
            min: None,
            max: None,
            step: None,
            choices: Vec::new(),
            label: None,
            group: None,
        }
    }

    #[test]
    fn summary_line_is_compact() {
        let mut w = num("width", 60.0);
        w.min = Some(40.0);
        w.max = Some(120.0);
        let mut style = num("style", 0.0);
        style.value = ParamValue::Text("round".into());
        style.choices = vec![ParamValue::Text("round".into()), ParamValue::Text("square".into())];
        let mut name = num("name", 0.0);
        name.value = ParamValue::Text("ADA".into());
        let mut lo = num("n", 3.0);
        lo.min = Some(1.0);
        let flag = Param { value: ParamValue::Bool(true), ..num("hollow", 0.0) };
        assert_eq!(
            params_line(&[w, style, name, lo, flag]),
            "params: width=60 [40..120], style=round {round,square}, name=\"ADA\", n=3 [1..], hollow=true"
        );
    }

    #[test]
    fn values_coerce_from_text_and_json() {
        assert_eq!(ParamValue::Text(" 80 ".into()).to_num(), Some(80.0));
        assert_eq!(ParamValue::Text("abc".into()).to_num(), None);
        assert_eq!(ParamValue::Text("inf".into()).to_num(), None);
        assert_eq!(ParamValue::Text("Yes".into()).to_bool(), Some(true));
        assert_eq!(ParamValue::Num(0.0).to_bool(), Some(false));
        assert_eq!(ParamValue::Num(2.0).to_bool(), None);
        assert_eq!(ParamValue::Num(2.5).to_text(), "2.5");
        let o = overrides_from_json(&serde_json::json!({"w": 80, "t": "BEN", "b": false})).unwrap();
        assert_eq!(o["w"], ParamValue::Num(80.0));
        assert_eq!(o["t"], ParamValue::Text("BEN".into()));
        assert_eq!(o["b"], ParamValue::Bool(false));
        assert!(overrides_from_json(&serde_json::json!({"w": [1]})).is_err());
        assert!(overrides_from_json(&serde_json::json!({"no-dash": 1})).is_err());
        assert!(overrides_from_json(&serde_json::json!([1])).is_err());
    }

    #[test]
    fn assignments_and_names() {
        assert_eq!(parse_assignment("width=80").unwrap(), ("width".into(), ParamValue::Text("80".into())));
        assert_eq!(parse_assignment("name=a=b").unwrap().1, ParamValue::Text("a=b".into()));
        assert_eq!(parse_assignment("name=").unwrap().1, ParamValue::Text(String::new()));
        assert!(parse_assignment("width").is_err());
        assert!(parse_assignment("2w=1").is_err());
        assert!(valid_name("_x9") && !valid_name("") && !valid_name("a.b") && !valid_name(&"a".repeat(65)));
    }

    #[test]
    fn json_round_trip_skips_empty_fields() {
        let mut p = num("width", 80.0);
        p.default = Some(ParamValue::Num(60.0));
        p.min = Some(40.0);
        let js = serde_json::to_string(&p).unwrap();
        assert_eq!(js, r#"{"name":"width","value":80.0,"default":60.0,"min":40.0}"#);
        assert_eq!(serde_json::from_str::<Param>(&js).unwrap(), p);
        assert_eq!(p.default_value(), &ParamValue::Num(60.0));
    }
}
