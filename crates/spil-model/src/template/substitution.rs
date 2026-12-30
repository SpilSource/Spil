use std::collections::BTreeMap;

use serde_json::Value;

use super::{TemplateError, segment};

const MAX_DEPTH: usize = 64;
const MAX_INSERTED_BYTES: usize = 1024 * 1024;

fn reference(value: &Value) -> Option<&Value> {
    value.as_object().filter(|obj| obj.len() == 1)?.get("input")
}

/// Replace exact `{input: name}` objects once, leaving keys, strings and other
/// objects literal. Collect first so an error cannot leave a half-expanded tree.
pub fn substitute(
    value: &mut Value,
    resolved: &BTreeMap<String, Value>,
) -> Result<(), TemplateError> {
    let mut edits = Vec::new();
    let mut remaining = MAX_INSERTED_BYTES;
    collect(value, resolved, &mut edits, &mut remaining, 0)?;
    for (slot, replacement) in edits {
        *slot = replacement.clone();
    }
    Ok(())
}

fn collect<'a, 'b>(
    value: &'a mut Value,
    resolved: &'b BTreeMap<String, Value>,
    edits: &mut Vec<(&'a mut Value, &'b Value)>,
    remaining: &mut usize,
    depth: usize,
) -> Result<(), TemplateError> {
    if depth > MAX_DEPTH {
        return Err(TemplateError::Limit("nesting depth"));
    }
    if let Some(input) = reference(value) {
        let name = input
            .as_str()
            .filter(|s| segment(s))
            .ok_or(TemplateError::InvalidReference)?;
        let replacement = resolved
            .get(name)
            .ok_or_else(|| TemplateError::UnknownInput(name.into()))?;
        charge(replacement, remaining, depth)?;
        edits.push((value, replacement));
        return Ok(());
    }
    match value {
        Value::Array(items) => {
            for item in items {
                collect(item, resolved, edits, remaining, depth + 1)?;
            }
        }
        Value::Object(obj) => {
            for (key, item) in obj {
                if key == "secret" && reference(item).is_some() {
                    return Err(TemplateError::SecretReference);
                }
                collect(item, resolved, edits, remaining, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}

// Bound amplification from repeated references before cloning any replacement.
// Count payload bytes, one byte per node and object key bytes, without serializing.
fn charge(value: &Value, remaining: &mut usize, depth: usize) -> Result<(), TemplateError> {
    if depth > MAX_DEPTH {
        return Err(TemplateError::Limit("nesting depth"));
    }
    const LIMIT: TemplateError = TemplateError::Limit("substitution size");
    let bytes = value.as_str().map_or(0, str::len);
    *remaining = remaining.checked_sub(1 + bytes).ok_or(LIMIT)?;
    match value {
        Value::Array(items) => {
            for item in items {
                charge(item, remaining, depth + 1)?;
            }
        }
        Value::Object(obj) => {
            for (key, item) in obj {
                if key == "secret" {
                    return Err(TemplateError::SecretReference);
                }
                *remaining = remaining.checked_sub(key.len()).ok_or(LIMIT)?;
                charge(item, remaining, depth + 1)?;
            }
        }
        _ => {}
    }
    Ok(())
}
