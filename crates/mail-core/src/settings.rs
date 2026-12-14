//! The app's few settings, in ewe.conf through `ewe-conf` (rule 1), domain
//! `[mail]` (docs/PLAN.md §4.7): `mail.remote_images`, `mail.mark_read`,
//! `mail.signatures."<email>"`. Nothing secret lives here.

use std::time::Duration;

use serde_json::{json, Value};

use crate::tools;

const LIMIT: Duration = Duration::from_secs(15);

/// The settings the window shows, defaults filled in.
pub async fn all() -> Value {
    let stored = tools::run_tool("ewe-conf", &["get", "mail"], None, LIMIT)
        .await
        .unwrap_or(Value::Null);
    shape(&stored)
}

/// The `[mail]` table → the §3.2 `settings` object.
pub fn shape(stored: &Value) -> Value {
    let pick = |k: &str, allowed: &[&str], dflt: &str| -> String {
        stored
            .get(k)
            .and_then(Value::as_str)
            .filter(|v| allowed.contains(v))
            .unwrap_or(dflt)
            .to_string()
    };
    let mut signatures = serde_json::Map::new();
    if let Some(sig) = stored.get("signatures").and_then(Value::as_object) {
        for (k, v) in sig {
            if let Some(t) = v.as_str() {
                signatures.insert(k.to_lowercase(), Value::from(t));
            }
        }
    }
    json!({
        "remote_images": pick("remote_images", &["ask", "always"], "ask"),
        "mark_read": pick("mark_read", &["open", "manual"], "open"),
        "signatures": Value::Object(signatures),
    })
}

/// The `ewe-conf` key and JSON value for a `set_setting` call, or why not.
pub fn validate(key: &str, value: &Value) -> Result<(String, String), String> {
    let text = value.as_str();
    match key {
        "remote_images" => match text {
            Some(v @ ("ask" | "always")) => Ok(("mail.remote_images".into(), v.to_string())),
            _ => Err("remote_images is \"ask\" or \"always\".".into()),
        },
        "mark_read" => match text {
            Some(v @ ("open" | "manual")) => Ok(("mail.mark_read".into(), v.to_string())),
            _ => Err("mark_read is \"open\" or \"manual\".".into()),
        },
        k if k.starts_with("signatures.") => {
            let email = k["signatures.".len()..].trim().to_lowercase();
            let clean = !email.is_empty()
                && email.len() <= 254
                && email.contains('@')
                && email
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "@.-_+".contains(c));
            if !clean {
                return Err("A signature belongs to an email address.".into());
            }
            let Some(t) = text else {
                return Err("A signature is text.".into());
            };
            if t.len() > 4000 {
                return Err("A signature is at most 4000 characters.".into());
            }
            // the value is passed JSON-encoded so ewe-conf keeps it a string
            // whatever it looks like ("true", "42", a line with quotes)
            Ok((
                format!("mail.signatures.\"{email}\""),
                serde_json::to_string(t).unwrap_or_default(),
            ))
        }
        _ => Err("That is not a mail setting.".into()),
    }
}

pub async fn set(key: &str, value: &Value) -> Result<(), String> {
    let (k, v) = validate(key, value)?;
    // --no-hooks: a mail setting never rebuilds the theme or reloads Hyprland
    let out = tools::run_tool("ewe-conf", &["set", "--no-hooks", &k, &v], None, LIMIT).await;
    match out {
        Ok(_) => Ok(()),
        // ewe-conf set prints nothing on success — "no JSON" is fine then
        Err(e) if e.ends_with("printed no JSON.") => Ok(()),
        Err(e) => Err(format!("The setting could not be saved: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_stored_values() {
        let s = shape(&Value::Null);
        assert_eq!(s["remote_images"], "ask");
        assert_eq!(s["mark_read"], "open");
        assert_eq!(s["signatures"], json!({}));
        let s = shape(&json!({"remote_images": "always", "mark_read": "weird",
                              "signatures": {"Me@Example.org": "-- \nMe", "x": 3}}));
        assert_eq!(s["remote_images"], "always");
        assert_eq!(s["mark_read"], "open");
        assert_eq!(s["signatures"], json!({"me@example.org": "-- \nMe"}));
    }

    #[test]
    fn keys_are_checked() {
        assert_eq!(
            validate("remote_images", &json!("always")).unwrap(),
            ("mail.remote_images".to_string(), "always".to_string())
        );
        assert!(validate("remote_images", &json!("yes")).is_err());
        assert!(validate("theme", &json!("x")).is_err());
        let (k, v) = validate("signatures.Me@example.org", &json!("-- \nMe \"quoted\"")).unwrap();
        assert_eq!(k, "mail.signatures.\"me@example.org\"");
        assert_eq!(v, "\"-- \\nMe \\\"quoted\\\"\"");
        assert!(validate("signatures.not an email", &json!("x")).is_err());
        assert!(validate("signatures.a@b.c\".d", &json!("x")).is_err());
    }
}
