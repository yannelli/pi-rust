//! ACP v1 forms have a flat set of primitive fields and single- or multi-select enums.

use pi_ai::json_schema::schema_errors;
use serde_json::{Map, Value, json};

use super::{DialogOptions, ExtensionUi, choose};

struct Field<'a> {
    name: &'a str,
    schema: &'a Value,
    kind: &'a str,
    required: bool,
    choices: Vec<(String, Value)>,
}

fn choices(schema: &Value, multiple: bool) -> Result<Vec<(String, Value)>, String> {
    let items = if multiple { &schema["items"] } else { schema };
    let titled = if multiple { "anyOf" } else { "oneOf" };
    let plain = &items["enum"];
    let options = &items[titled];
    let mut choices = Vec::new();
    match (plain, options) {
        (Value::Array(values), Value::Null) if items["type"] == "string" => {
            for value in values {
                let label = value.as_str().ok_or("Expected a string choice")?;
                choices.push((format!("{label:?}"), value.clone()));
            }
        }
        (Value::Null, Value::Array(values)) if !multiple || items.get("type").is_none() => {
            for option in values {
                let title = option["title"].as_str().ok_or("Missing choice title")?;
                let value = option["const"].as_str().ok_or("Expected a string choice")?;
                choices.push((format!("{} ({value:?})", title.escape_debug()), Value::from(value)));
            }
        }
        (Value::Null, Value::Null) if !multiple => return Ok(choices),
        _ => return Err("Invalid elicitation choices".into()),
    }
    if choices.is_empty() || choices.iter().enumerate().any(|(i, (_, v))| choices[..i].iter().any(|(_, x)| x == v)) {
        return Err("Expected distinct elicitation choices".into());
    }
    Ok(choices)
}

fn sensitive(label: &str) -> bool {
    let key = label.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    matches!(key.as_str(), "secret" | "token" | "pin" | "otp" | "cvv")
        || [
            "password",
            "passphrase",
            "apikey",
            "accesstoken",
            "refreshtoken",
            "privatekey",
            "recoverycode",
            "creditcard",
            "clientsecret",
        ]
        .iter()
        .any(|word| key.contains(word))
}

fn check_constraints(property: &Value, kind: &str) -> Result<(), String> {
    let (min, max) = match kind {
        "string" => {
            if !property["format"].is_null()
                && !matches!(property["format"].as_str(), Some("email" | "uri" | "date" | "date-time"))
            {
                return Err("Unsupported elicitation format".into());
            }
            if !property["pattern"].is_null() {
                let pattern = property["pattern"].as_str().ok_or("Expected a string pattern")?;
                regex::Regex::new(pattern).map_err(|_| "Invalid elicitation pattern")?;
            }
            ("minLength", "maxLength")
        }
        "array" => ("minItems", "maxItems"),
        "number" | "integer" => ("minimum", "maximum"),
        _ => return Ok(()),
    };
    for bound in [&property[min], &property[max]] {
        let valid = match kind {
            "integer" => bound.is_i64(),
            "number" => bound.is_number(),
            _ => bound.is_u64(),
        };
        if !bound.is_null() && !valid {
            return Err("Invalid elicitation bound".into());
        }
    }
    if let (Some(low), Some(high)) = (property[min].as_f64(), property[max].as_f64())
        && low > high
    {
        return Err("Inverted elicitation bounds".into());
    }
    Ok(())
}

fn fields(schema: &Value) -> Result<Vec<Field<'_>>, String> {
    if !schema.is_object() || schema.get("type").is_some_and(|t| t != "object") {
        return Err("Expected an object elicitation schema".into());
    }
    let properties = match schema.get("properties") {
        Some(value) => value.as_object().ok_or("Invalid elicitation properties")?,
        None if schema["required"].is_null() || schema["required"].as_array().is_some_and(Vec::is_empty) => {
            return Ok(Vec::new());
        }
        None => return Err("Missing required elicitation properties".into()),
    };
    let required = match &schema["required"] {
        Value::Null => &[][..],
        Value::Array(names) if names.iter().all(|name| name.as_str().is_some_and(|s| properties.contains_key(s))) => {
            names.as_slice()
        }
        _ => return Err("Invalid required elicitation fields".into()),
    };
    let mut fields = Vec::new();
    for (name, property) in properties {
        if sensitive(name) || ["title", "description"].iter().any(|key| property[*key].as_str().is_some_and(sensitive))
        {
            return Err("Credentials require URL mode".into());
        }
        let kind = property["type"].as_str().ok_or("Missing elicitation field type")?;
        let choices = match kind {
            "string" | "array" => choices(property, kind == "array")?,
            "boolean" => vec![("Yes".into(), json!(true)), ("No".into(), json!(false))],
            "integer" | "number" => Vec::new(),
            _ => return Err("Unsupported elicitation field type".into()),
        };
        check_constraints(property, kind)?;
        if kind == "array" && property["minItems"].as_u64().is_some_and(|n| n > choices.len() as u64) {
            return Err("Not enough elicitation choices".into());
        }
        if !property["default"].is_null() && !schema_errors(property, &property["default"]).is_empty() {
            return Err("Invalid elicitation default".into());
        }
        let required = required.iter().any(|key| key == name);
        fields.push(Field { name, schema: property, kind, required, choices });
    }
    Ok(fields)
}

impl Field<'_> {
    async fn select_many(&self, ui: &dyn ExtensionUi, title: &str, current: &Value) -> Option<Value> {
        let mut selected = current.as_array().cloned().unwrap_or_default();
        let mut prompt = title.to_string();
        loop {
            let mut labels: Vec<String> = self
                .choices
                .iter()
                .map(|(label, value)| {
                    let mark = if selected.contains(value) { 'x' } else { ' ' };
                    format!("[{mark}] {label}")
                })
                .collect();
            labels.push("Done".into());
            if !self.required {
                labels.push("Skip".into());
            }
            let index = choose(ui, &prompt, &labels).await?;
            if let Some((_, value)) = self.choices.get(index) {
                if selected.contains(value) {
                    selected.retain(|item| item != value);
                } else {
                    selected.push(value.clone());
                }
            } else if index == self.choices.len() {
                let value = Value::Array(selected);
                if let Some(error) = schema_errors(self.schema, &value).first() {
                    prompt = format!("{title}\n{}", error.escape_debug());
                    selected = value.as_array()?.clone();
                } else {
                    return Some(value);
                }
            } else {
                return Some(Value::Null);
            }
        }
    }

    async fn input(&self, ui: &dyn ExtensionUi, title: &str, current: &Value) -> Option<Value> {
        let mut prefill = match current {
            Value::Null => None,
            Value::String(text) => Some(text.clone()),
            value => Some(value.to_string()),
        };
        let mut prompt = title.to_string();
        for _ in 0..3 {
            let opts = DialogOptions { prefill, ..DialogOptions::default() };
            let answer = ui.input(&prompt, None, opts).await?;
            let text = answer.trim();
            if text.is_empty() && !self.required {
                return Some(Value::Null);
            }
            let value = match self.kind {
                "integer" => text.parse::<i64>().ok().map(Value::from),
                "number" => text.parse::<f64>().ok().filter(|n| n.is_finite()).map(Value::from),
                _ => (!text.is_empty()).then(|| Value::from(answer.as_str())),
            };
            if let Some(value) = value {
                let errors = schema_errors(self.schema, &value);
                let Some(error) = errors.first() else { return Some(value) };
                prompt = format!("{title}\n{}", error.escape_debug());
            } else {
                prompt = format!("{title}\nEnter a valid {}.", self.kind);
            }
            prefill = Some(answer);
        }
        None
    }

    async fn fill(&self, ui: &dyn ExtensionUi, title: &str, content: &mut Map<String, Value>) -> Option<()> {
        let mut prompt = format!("{title}\n\n{} ({})", self.name.escape_debug(), self.kind);
        if !self.required {
            prompt.push_str(" (optional)");
        }
        for key in ["title", "description", "format"] {
            if let Some(label) = self.schema[key].as_str() {
                prompt.push_str(&format!("\n{}", label.escape_debug()));
            }
        }
        let current = content.get(self.name).unwrap_or(&self.schema["default"]);
        let value = if self.kind == "array" {
            self.select_many(ui, &prompt, current).await?
        } else if self.choices.is_empty() {
            self.input(ui, &prompt, current).await?
        } else {
            let mut choices = self.choices.clone();
            if let Some(i) = choices.iter().position(|(_, value)| value == current) {
                choices[..=i].rotate_right(1);
            }
            if !self.required {
                choices.push(("Skip".into(), Value::Null));
            }
            let (labels, values): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
            let index = choose(ui, &prompt, &labels).await?;
            values[index].clone()
        };
        if value.is_null() {
            content.remove(self.name);
        } else {
            content.insert(self.name.into(), value);
        }
        Some(())
    }
}

pub(super) async fn ask(ui: &dyn ExtensionUi, agent: &str, message: &str, schema: &Value) -> Result<Value, String> {
    if sensitive(message) {
        return Err("Credentials require URL mode".into());
    }
    let fields = fields(schema)?;
    let title = format!(
        "{} asks: {}\nDo not enter passwords or other credentials.",
        agent.escape_debug(),
        message.escape_debug()
    );
    let cancel = json!({"action":"cancel"});
    let decline = json!({"action":"decline"});
    let mut content = Map::new();
    if !fields.is_empty() {
        match choose(ui, &title, &["Respond", "Decline", "Cancel"].map(String::from)).await {
            Some(0) => {}
            Some(1) => return Ok(decline),
            _ => return Ok(cancel),
        }
        for field in &fields {
            if field.fill(ui, &title, &mut content).await.is_none() {
                return Ok(cancel);
            }
        }
    }
    let mut labels = vec!["Accept".into(), "Decline".into(), "Cancel".into()];
    labels.extend(fields.iter().map(|field| format!("Edit {}", field.name.escape_debug())));
    loop {
        let review = format!("{title}\n\nReview your answers:\n{:#}", Value::Object(content.clone()));
        match choose(ui, &review, &labels).await {
            Some(0) => {
                let answer = Value::Object(content);
                if !schema_errors(schema, &answer).is_empty() {
                    return Err("Answers do not match the elicitation schema".into());
                }
                return Ok(json!({"action":"accept", "content":answer}));
            }
            Some(1) => return Ok(decline),
            None | Some(2) => return Ok(cancel),
            Some(index) => {
                if fields[index - 3].fill(ui, &title, &mut content).await.is_none() {
                    return Ok(cancel);
                }
            }
        }
    }
}
