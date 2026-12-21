use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

enum Shape {
    Any,
    Text,
    Trimmed,
    Flag,
    List(&'static Shape),
    Record { trim_keys: bool, value: &'static Shape },
    Struct(&'static [(&'static str, Shape)]),
    Required(&'static Shape),
}

const SETTING: Shape =
    Shape::Struct(&[("value", Shape::Required(&Shape::Any)), ("locked", Shape::Required(&Shape::Flag))]);
const ENVIRONMENT_VARIABLE: Shape =
    Shape::Struct(&[("name", Shape::Required(&Shape::Trimmed)), ("value", Shape::Required(&Shape::Text))]);
const PROVIDER_INSTANCE: Shape = Shape::Struct(&[
    ("locked", Shape::Required(&Shape::Flag)),
    ("environment", Shape::List(&ENVIRONMENT_VARIABLE)),
    ("binaryPath", Shape::Trimmed),
    ("launchArgs", Shape::Trimmed),
]);
const PROVIDER_LIMITS: Shape = Shape::Struct(&[
    ("allowedDrivers", Shape::List(&Shape::Trimmed)),
    ("instances", Shape::Record { trim_keys: true, value: &PROVIDER_INSTANCE }),
]);
const UPDATES: Shape = Shape::Struct(&[
    ("mode", Shape::Required(&Shape::Text)),
    ("feedUrl", Shape::Trimmed),
    ("allowNightly", Shape::Flag),
]);
const LIMITS: Shape = Shape::Struct(&[
    ("maxRuntimeMode", Shape::Text),
    ("clients", Shape::List(&Shape::Text)),
    ("connect", Shape::Flag),
    ("webhookTasks", Shape::Flag),
    ("telemetry", Shape::Flag),
    ("browserCookieImport", Shape::Flag),
    ("providers", PROVIDER_LIMITS),
    ("updates", UPDATES),
]);
const DOCUMENT: Shape = Shape::Struct(&[
    ("schemaVersion", Shape::Required(&Shape::Any)),
    ("organization", Shape::Required(&Shape::Trimmed)),
    ("supportUrl", Shape::Trimmed),
    ("settings", Shape::Record { trim_keys: false, value: &SETTING }),
    ("limits", LIMITS),
]);

/// The policy document as T3 Code's schema encodes it, or `None` when it does not have the
/// schema's shape. Value checks T3 also makes, such as which settings a policy may manage, are not
/// repeated here.
pub fn normalize(doc: &Value) -> Option<Value> {
    let doc = encode(&DOCUMENT, doc)?;
    let organization = doc["organization"].as_str().is_some_and(|o| !o.is_empty());
    (organization && doc["schemaVersion"].as_f64() == Some(1.0)).then_some(doc)
}

/// T3 Code's fingerprint of a managed policy document, as `server-runtime.json` records it:
/// the first 12 hex digits of the SHA-256 of the JSON of the normalized document.
pub fn fingerprint(doc: &Value) -> Option<String> {
    let mut json = String::new();
    write_js(&normalize(doc)?, &mut json);
    let hex: String = Sha256::digest(json.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    Some(hex[..12].to_string())
}

fn encode(shape: &Shape, value: &Value) -> Option<Value> {
    match shape {
        Shape::Any => Some(value.clone()),
        Shape::Required(inner) => encode(inner, value),
        Shape::Text => value.is_string().then(|| value.clone()),
        Shape::Trimmed => Some(Value::String(js_trim(value.as_str()?).to_string())),
        Shape::Flag => value.is_boolean().then(|| value.clone()),
        Shape::List(item) => value.as_array()?.iter().map(|v| encode(item, v)).collect::<Option<_>>().map(Value::Array),
        Shape::Record { trim_keys, value: item } => {
            let mut out = Map::new();
            for (key, v) in value.as_object()? {
                let key = if *trim_keys { js_trim(key) } else { key };
                out.insert(key.to_string(), encode(item, v)?);
            }
            Some(Value::Object(out))
        }
        Shape::Struct(fields) => {
            let object = value.as_object()?;
            if object.keys().any(|k| fields.iter().all(|(name, _)| name != k)) {
                return None;
            }
            let mut out = Map::new();
            for (name, field) in *fields {
                match object.get(*name) {
                    Some(v) => _ = out.insert((*name).to_string(), encode(field, v)?),
                    None if matches!(field, Shape::Required(_)) => return None,
                    None => {}
                }
            }
            Some(Value::Object(out))
        }
    }
}

fn js_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c == '\u{feff}' || (c != '\u{85}' && c.is_whitespace()))
}

fn write_js(value: &Value, out: &mut String) {
    match value {
        Value::Number(n) => out.push_str(&js_number(n.as_f64().unwrap_or(f64::NAN))),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_js(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let index = |k: &str| k.parse::<u32>().ok().filter(|n| *n != u32::MAX && n.to_string() == k);
            let mut keys: Vec<&String> = map.keys().filter(|k| index(k).is_some()).collect();
            keys.sort_by_key(|k| index(k));
            keys.extend(map.keys().filter(|k| index(k).is_none()));
            out.push('{');
            for (i, key) in keys.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write_js(&map[key], out);
            }
            out.push('}');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

fn js_number(f: f64) -> String {
    if f == 0.0 {
        return "0".into();
    }
    let shortest = serde_json::Number::from_f64(f.abs()).map(|n| n.to_string()).unwrap_or_default();
    let (mantissa, exp) = shortest.split_once(['e', 'E']).unwrap_or((&shortest, "0"));
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let all = format!("{int}{frac}");
    let significant = all.trim_start_matches('0');
    let n = int.len() as i32 - (all.len() - significant.len()) as i32 + exp.parse::<i32>().unwrap_or(0);
    let digits = significant.trim_end_matches('0');
    let k = digits.len() as i32;
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat(-n as usize))
    } else {
        let rest = if k > 1 { format!(".{}", &digits[1..]) } else { String::new() };
        format!("{}{rest}e{}{}", &digits[..1], if n > 0 { '+' } else { '-' }, (n - 1).abs())
    };
    if f < 0.0 { format!("-{body}") } else { body }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_as_javascript_does() {
        for (n, js) in [
            (30.0, "30"),
            (0.1, "0.1"),
            (-1.5, "-1.5"),
            (1e21, "1e+21"),
            (123456789012345680000.0, "123456789012345680000"),
            (1e-7, "1e-7"),
            (0.000001, "0.000001"),
            (1.25e-10, "1.25e-10"),
            (-0.0, "0"),
            (665948771516340.2, "665948771516340.2"),
            (1.0000000000000002, "1.0000000000000002"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (100.0, "100"),
            (0.001, "0.001"),
        ] {
            assert_eq!(js_number(n), js, "{n}");
        }
    }

    #[test]
    fn index_keys_come_first_as_in_javascript() {
        let mut out = String::new();
        write_js(&serde_json::from_str(r#"{"z":1,"10":2,"2":3,"02":4,"a":5}"#).unwrap(), &mut out);
        assert_eq!(out, r#"{"2":3,"10":2,"z":1,"02":4,"a":5}"#);
    }
}
