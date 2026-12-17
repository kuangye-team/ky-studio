use super::Template;
use crate::{
    data::*,
    error::{Error, Result},
};
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Clone, Serialize)]
pub(super) struct Numeric {
    default: Value,
    min: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
    step: f64,
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub(super) enum ParameterSchema {
    String {
        default: Value,
        required: bool,
        max_length: usize,
        #[serde(skip_serializing_if = "Option::is_none")]
        choices: Option<Vec<Value>>,
    },
    Integer(Numeric),
    Number(Numeric),
}

impl ParameterSchema {
    fn resolve(w: &Value, key: &str, default: Value) -> Self {
        if default.is_string() {
            return Self::String {
                default,
                required: strings(&w["required_parameters"]).any(|p| p == key),
                max_length: 16000,
                choices: w["choices"][key].as_array().cloned(),
            };
        }
        let rule = &w["limits"][key];
        let (min, max, step) = match (json_str(&w["kind"]), key) {
            (_, "seed") => (-1., Some(9007199254740991.), 1.),
            ("image", "cfg") => (0., Some(100.), 0.),
            ("image", "steps") => (1., Some(4096.), 1.),
            _ => (0., None, 0.),
        };
        let step = rule["step"].as_f64().unwrap_or(step);
        let decimal = default.is_f64()
            || step.fract() != 0.
            || key == "cfg"
            || w["kind"] == "video" && matches!(key, "duration" | "fps" | "strength");
        let numeric = Numeric {
            default,
            min: rule["min"].as_f64().unwrap_or(min),
            max: rule["max"].as_f64().or(max),
            step: if !decimal && step == 0. { 1. } else { step },
        };
        if decimal {
            Self::Number(numeric)
        } else {
            Self::Integer(numeric)
        }
    }

    fn validate(&self, key: &str, value: &Value) -> Result<()> {
        match self {
            Self::String {
                required,
                max_length,
                choices,
                ..
            } => {
                let text = value
                    .as_str()
                    .filter(|s| s.chars().count() <= *max_length)
                    .ok_or_else(|| Error::invalid("Use at most 16,000 characters."))?;
                if *required && text.trim().is_empty() {
                    return Err(Error::invalid("Enter the text required by this model."));
                }
                if choices.as_ref().is_some_and(|items| !items.contains(value)) {
                    return Err(Error::invalid(
                        "Choose one of the options provided by this model.",
                    ));
                }
            }
            Self::Integer(rule) | Self::Number(rule) => {
                let Numeric { min, max, step, .. } = rule;
                let n = value.as_f64().ok_or_else(|| {
                    Error::invalid("Check the numbers in the generation settings.")
                })?;
                if (matches!(self, Self::Integer(_)) && !value.is_i64())
                    || n < *min
                    || max.is_some_and(|m| n > m)
                {
                    return Err(Error::invalid(format!(
                        "Check the allowed range for {key}."
                    )));
                }
                if *step > 0. {
                    let delta = (n - min) / step;
                    if (delta - delta.round()).abs() > 1e-7 {
                        return Err(Error::invalid(format!(
                            "Use values starting at {min}, in increments of {step}."
                        )));
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn compile(w: &mut Value) -> BTreeMap<String, ParameterSchema> {
    let rules: BTreeMap<_, _> = object(&w["defaults"])
        .iter()
        .map(|(key, value)| (key.clone(), ParameterSchema::resolve(w, key, value.clone())))
        .collect();
    w["parameter_schema"] = json!(rules);
    for (key, rule) in &rules {
        if let ParameterSchema::Integer(bounds) | ParameterSchema::Number(bounds) = rule {
            let Numeric { min, max, step, .. } = bounds;
            let limit = &mut w["limits"][key];
            if limit["min"].is_null() {
                limit["min"] = json!(min);
            }
            if limit["max"].is_null() && max.is_some() {
                limit["max"] = json!(max);
            }
            limit["step"] = json!(step);
        }
    }
    rules
}

pub(crate) fn parameters(t: &Template, params: &Value) -> Result<Value> {
    let w = &t.catalog;
    if !params.is_object() || object(params).keys().any(|k| !t.schema.contains_key(k)) {
        return Err(Error::invalid(
            "This model does not support the selected settings.",
        ));
    }
    let mut values = w["defaults"].clone();
    merge(&mut values, params);
    for (key, value) in object(&values) {
        t.schema[key].validate(key, value)?;
    }
    if w["edit_video"].is_object() && values["edit_size"] == "custom" {
        super::video::check_size(w, &values, None)?;
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflows::Catalog;

    #[test]
    fn form_and_engine_share_parameter_rules() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        let catalog = Catalog::load(root).unwrap();
        let cases = read(root.join("shared/tests/parameter-schema.json")).unwrap();
        for case in array(&cases) {
            let t = catalog.template(json_str(&case["workflow"])).unwrap();
            let key = json_str(&case["key"]);
            let rule = &t.catalog["parameter_schema"][key];
            assert_eq!(object(rule).len(), object(&case["rule"]).len());
            for (field, expected) in object(&case["rule"]) {
                if expected.is_number() {
                    assert_eq!(rule[field].as_f64(), expected.as_f64(), "{key}.{field}");
                } else {
                    assert_eq!(&rule[field], expected, "{key}.{field}");
                }
            }
            for group in ["valid", "invalid"] {
                for value in array(&case[group]) {
                    assert_eq!(
                        t.schema[key].validate(key, value).is_ok(),
                        group == "valid",
                        "{key}={value}"
                    );
                }
            }
        }
        for t in &catalog.templates {
            let w = &t.catalog;
            for (key, value) in object(&w["defaults"]) {
                assert_eq!(w["parameter_schema"][key]["default"], *value);
                if !strings(&w["required_parameters"]).any(|s| s == key) {
                    t.schema[key].validate(key, value).unwrap();
                }
            }
        }
    }
}
