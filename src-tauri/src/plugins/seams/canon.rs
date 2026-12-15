//! The canonical bytes a signature covers, as node-one writes them (REQ-SIGN-1):
//! the whole ingest body minus `sig`, recursively key-sorted, no whitespace.
//! Numbers must be whole (a float has no one spelling across languages), so a
//! body Kyma signs carries only strings, booleans, null, whole numbers, arrays
//! and objects; `check` says so before anything is signed.

use serde_json::Value;

/// Canonical JSON of a value: keys sorted, compact.
pub fn canon(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys.into_iter().map(|k| format!("{}:{}", serde_json::to_string(k).expect("a string"), canon(&m[k]))).collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(canon).collect::<Vec<_>>().join(",")),
        other => serde_json::to_string(other).expect("plain data"),
    }
}

/// What gets signed: `canon` of the body without its `sig`.
pub fn signing_bytes(body: &Value) -> Vec<u8> {
    match body {
        Value::Object(m) => {
            let mut rest = m.clone();
            rest.remove("sig");
            canon(&Value::Object(rest)).into_bytes()
        }
        _ => b"null".to_vec(),
    }
}

/// A body is fit to sign when it holds no float (and so no number whose spelling could differ).
pub fn check(v: &Value) -> Result<(), String> {
    match v {
        Value::Number(n) if !(n.is_i64() || n.is_u64()) => Err(format!("{n} is not a whole number: a signature needs one spelling")),
        Value::Object(m) => m.values().try_for_each(check),
        Value::Array(a) => a.iter().try_for_each(check),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_sort_and_sig_is_left_out() {
        let b = json!({"z": 1, "a": {"y": [1, "x"], "b": null}, "sig": "AAAA"});
        assert_eq!(String::from_utf8(signing_bytes(&b)).unwrap(), r#"{"a":{"b":null,"y":[1,"x"]},"z":1}"#);
    }

    #[test]
    fn strings_escape_the_way_javascript_does() {
        let b = json!({"t": "line\nbreak \"q\" \\ tab\t é \u{1}"});
        assert_eq!(canon(&b), "{\"t\":\"line\\nbreak \\\"q\\\" \\\\ tab\\t é \\u0001\"}");
    }

    #[test]
    fn a_float_is_not_signable() {
        assert!(check(&json!({"a": [1, 2]})).is_ok());
        assert!(check(&json!({"a": {"b": 1.5}})).is_err());
    }
}
