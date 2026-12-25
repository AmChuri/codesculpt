//! Customizer parameters: `width = param("width", 60, min=40, max=120, step=1, label="Width (mm)")`
//! returns the value to use: the default, or the caller's override (CLI `--set`, MCP `params`,
//! WASM `set_params`, a customizer page). See `codesculpt_core::params`.

use crate::pipeline::Val;
use codesculpt_core::params::{valid_name, Param, ParamValue};
use codesculpt_core::Scene;
use std::collections::HashMap;

/// Keywords of `param()`.
pub(crate) const PARAM_KW: &[&str] = &["name", "default", "min", "max", "step", "choices", "label", "group"];

/// Most parameters one evaluation may declare.
const MAX_PARAMS: usize = 256;
/// Most entries in `choices=[...]`.
const MAX_CHOICES: usize = 256;

fn to_param_value(v: &Val, what: &str, ctx: &str) -> Result<ParamValue, String> {
    match v {
        Val::Num(n) if n.is_finite() => Ok(ParamValue::Num(*n)),
        Val::Bool(b) => Ok(ParamValue::Bool(*b)),
        Val::Str(s) | Val::BareAxis(s) => Ok(ParamValue::Text(s.clone())),
        _ => Err(format!("{ctx}: {what} must be a number, true/false or a string")),
    }
}

fn to_val(v: &ParamValue) -> Val {
    match v {
        ParamValue::Num(n) => Val::Num(*n),
        ParamValue::Bool(b) => Val::Bool(*b),
        ParamValue::Text(s) => Val::Str(s.clone()),
    }
}

fn same_choice(a: &ParamValue, b: &ParamValue) -> bool {
    match (a, b) {
        (ParamValue::Num(x), ParamValue::Num(y)) => (x - y).abs() <= 1e-9 * x.abs().max(1.0),
        (ParamValue::Text(x), ParamValue::Text(y)) => x == y,
        _ => false,
    }
}

fn opt_num(kw: &HashMap<String, Val>, key: &str, ctx: &str) -> Result<Option<f64>, String> {
    match kw.get(key) {
        None => Ok(None),
        Some(v) => {
            let n = v.as_num(&format!("{ctx}: {key}="))?;
            if n.is_finite() {
                Ok(Some(n))
            } else {
                Err(format!("{ctx}: {key}= must be a finite number"))
            }
        }
    }
}

fn opt_text(kw: &HashMap<String, Val>, key: &str, ctx: &str) -> Result<Option<String>, String> {
    match kw.get(key) {
        None => Ok(None),
        Some(Val::Str(s) | Val::BareAxis(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{ctx}: {key}= must be a string")),
    }
}

fn list_text(choices: &[ParamValue]) -> String {
    choices.iter().map(ParamValue::to_text).collect::<Vec<_>>().join(", ")
}

/// `param(name, default, min=, max=, step=, choices=, label=, group=)`.
pub(crate) fn eval_param(
    scene: &mut Scene,
    declared: &mut Vec<Param>,
    pos: &[Val],
    kw: &HashMap<String, Val>,
    ctx: &str,
) -> Result<Val, String> {
    for (slot, key) in ["name", "default"].iter().enumerate() {
        if slot < pos.len() && kw.contains_key(*key) {
            return Err(format!("{ctx}: '{key}' given both by position and by keyword"));
        }
    }
    let name = match kw.get("name").or_else(|| pos.first()) {
        Some(Val::Str(s) | Val::BareAxis(s)) => s.clone(),
        Some(_) => return Err(format!("{ctx}: the name must be a string: param(\"width\", 60)")),
        None => return Err(format!("{ctx}: missing name and default: width = param(\"width\", 60, min=40, max=120)")),
    };
    if !valid_name(&name) {
        return Err(format!(
            "{ctx}: '{name}' is not a parameter name (letters, digits and _, starting with a letter; it is used in --set {name}=... and in share links)"
        ));
    }
    let ctx = format!("{ctx} '{name}'");
    let ctx = ctx.as_str();
    let default = match kw.get("default").or_else(|| pos.get(1)) {
        Some(v) => to_param_value(v, "the default", ctx)?,
        None => return Err(format!("{ctx}: missing default value: param(\"{name}\", 60)")),
    };
    let (min, max, step) = (opt_num(kw, "min", ctx)?, opt_num(kw, "max", ctx)?, opt_num(kw, "step", ctx)?);
    let choices: Vec<ParamValue> = match kw.get("choices") {
        None => Vec::new(),
        Some(Val::List(items)) => items.iter().map(|v| to_param_value(v, "each choice", ctx)).collect::<Result<_, _>>()?,
        Some(_) => return Err(format!("{ctx}: choices= must be a list, e.g. choices=[\"round\", \"square\"]")),
    };
    let label = opt_text(kw, "label", ctx)?;
    let group = opt_text(kw, "group", ctx)?;

    let ranged = min.is_some() || max.is_some() || step.is_some();
    if !choices.is_empty() {
        if ranged {
            return Err(format!("{ctx}: choices= cannot be combined with min=, max= or step="));
        }
        if choices.len() > MAX_CHOICES {
            return Err(format!("{ctx}: {} choices exceed the limit ({MAX_CHOICES})", choices.len()));
        }
        let numeric = matches!(default, ParamValue::Num(_));
        if matches!(default, ParamValue::Bool(_))
            || choices.iter().any(|c| matches!(c, ParamValue::Num(_)) != numeric || matches!(c, ParamValue::Bool(_)))
        {
            return Err(format!("{ctx}: choices and the default must all be numbers or all be strings"));
        }
        if !choices.iter().any(|c| same_choice(c, &default)) {
            return Err(format!(
                "{ctx}: the default {} is not one of the choices ({})",
                default.to_text(),
                list_text(&choices)
            ));
        }
    } else if ranged {
        let ParamValue::Num(d) = default else {
            return Err(format!("{ctx}: min=, max= and step= are for number parameters"));
        };
        if let (Some(lo), Some(hi)) = (min, max) {
            if lo > hi {
                return Err(format!("{ctx}: min ({lo}) is greater than max ({hi})"));
            }
        }
        if step.is_some_and(|s| s <= 0.0) {
            return Err(format!("{ctx}: step= must be greater than 0"));
        }
        if min.is_some_and(|lo| d < lo) || max.is_some_and(|hi| d > hi) {
            return Err(format!("{ctx}: the default {d} is outside min..max ({})", range_text(min, max)));
        }
    }

    let value = match scene.params.overrides.get(&name).cloned() {
        None => default.clone(),
        Some(ov) => apply_override(scene, &name, &default, &ov, min, max, &choices, ctx)?,
    };
    let param = Param {
        name: name.clone(),
        default: (value != default).then(|| default.clone()),
        value,
        min,
        max,
        step,
        choices,
        label,
        group,
    };
    if let Some(prev) = declared.iter().find(|p| p.name == name) {
        // the same declaration again (a def or a loop): the same value
        if *prev != param {
            return Err(format!("{ctx}: declared twice with different settings; give each param() its own name"));
        }
        return Ok(to_val(&prev.value));
    }
    if declared.len() >= MAX_PARAMS {
        return Err(format!("{ctx}: more than {MAX_PARAMS} parameters in one script"));
    }
    let out = to_val(&param.value);
    declared.push(param);
    Ok(out)
}

fn range_text(min: Option<f64>, max: Option<f64>) -> String {
    let f = |v: Option<f64>| v.map(|n| n.to_string()).unwrap_or_default();
    format!("{}..{}", f(min), f(max))
}

/// The value an override gives: read as the declaration's kind, held inside min..max (with a
/// warning), or the default (with a warning) when it is not one of the choices.
#[expect(clippy::too_many_arguments, reason = "the parts of one declaration")]
fn apply_override(
    scene: &mut Scene,
    name: &str,
    default: &ParamValue,
    ov: &ParamValue,
    min: Option<f64>,
    max: Option<f64>,
    choices: &[ParamValue],
    ctx: &str,
) -> Result<ParamValue, String> {
    let given = || match ov {
        ParamValue::Text(s) => format!("{s:?}"),
        other => other.to_text(),
    };
    if !choices.is_empty() {
        let read = match default {
            ParamValue::Num(_) => ov.to_num().map(ParamValue::Num),
            _ => Some(ParamValue::Text(ov.to_text())),
        };
        if let Some(c) = read.and_then(|r| choices.iter().find(|c| same_choice(c, &r))) {
            return Ok(c.clone());
        }
        scene.push_warning(format!(
            "param {name}={} is not one of the choices ({}); using {}",
            given(),
            list_text(choices),
            default.to_text()
        ));
        return Ok(default.clone());
    }
    match default {
        ParamValue::Num(_) => {
            let v = ov
                .to_num()
                .ok_or_else(|| format!("{ctx}: the value {} is not a number", given()))?;
            let held = v.max(min.unwrap_or(f64::NEG_INFINITY)).min(max.unwrap_or(f64::INFINITY));
            if held != v {
                scene.push_warning(format!(
                    "param {name}={v} clamped to {held} (range {})",
                    range_text(min, max)
                ));
            }
            Ok(ParamValue::Num(held))
        }
        ParamValue::Bool(_) => ov
            .to_bool()
            .map(ParamValue::Bool)
            .ok_or_else(|| format!("{ctx}: the value {} is not true or false", given())),
        ParamValue::Text(_) => Ok(ParamValue::Text(ov.to_text())),
    }
}

/// After a successful evaluation: remember what it declared, and warn about overrides that no
/// `param()` used (a typo in `--set`, or a link made for an older version of the script).
pub(crate) fn finish(scene: &mut Scene, declared: Vec<Param>) {
    let unused: Vec<String> = scene
        .params
        .overrides
        .keys()
        .filter(|k| !declared.iter().any(|p| &p.name == *k))
        .cloned()
        .collect();
    for k in unused {
        let near = declared
            .iter()
            .map(|p| (crate::pipeline::edit_distance(&k, &p.name), p.name.as_str()))
            .filter(|(d, _)| *d <= 2)
            .min()
            .map(|(_, n)| format!(" (did you mean '{n}'?)"))
            .unwrap_or_default();
        let have = if declared.is_empty() {
            "the script declares no param()".to_string()
        } else {
            format!("params: {}", declared.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "))
        };
        scene.push_warning(format!("param '{k}' is not in this script{near}, so its value was ignored ({have})"));
    }
    scene.params.declared = declared;
}
