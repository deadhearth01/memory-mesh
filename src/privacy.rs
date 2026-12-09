//! Privacy Shield powered by Parda (https://github.com/deadhearth01/parda),
//! the author's local, on-device PII filter.
//!
//! MemoryMesh reasons over raw values locally (so conflict detection stays exact),
//! but every value that leaves the machine to a cloud agent (MCP / HTTP recall)
//! is served in its Parda-redacted form when PII was detected at ingest.
//! Optional: if `parda` is not installed, or MEMORYMESH_PRIVACY=off, it is a no-op.

use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Result of a Parda scan.
pub struct Shield {
    /// Detected PII kinds (e.g. `EMAIL`, `PAN`).
    pub kinds: Vec<String>,
    /// Value with PII replaced by tags.
    pub redacted: String,
}

fn bin() -> String {
    std::env::var("PARDA_BIN").unwrap_or_else(|_| "parda".into())
}

/// True when Parda is installed and `MEMORYMESH_PRIVACY` is not `off`.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if std::env::var("MEMORYMESH_PRIVACY")
            .map(|v| v == "off" || v == "0")
            .unwrap_or(false)
        {
            return false;
        }
        Command::new(bin())
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

/// Human-readable shield status.
pub fn status() -> &'static str {
    if enabled() {
        "on (parda)"
    } else {
        "off (install parda to enable PII shielding)"
    }
}

/// Scan a fact value *with its attribute as context*, the way a person reads a form:
/// `pan_number = ABCDE1234F` is sent to Parda as `pan number: ABCDE1234F`.
///
/// Context matters: identifiers such as a PAN or an Aadhaar number are only
/// recognisable next to their label (measured: a bare `ABCDE1234F` is not flagged,
/// `pan number: ABCDE1234F` is). The label is stripped again from the result. If the
/// labelled scan cannot be mapped back, the bare value is scanned instead.
pub fn scan_in_context(attribute: &str, value: &str) -> Option<Shield> {
    if !enabled() {
        return None;
    }
    let label = attribute.replace(['_', '-', '.'], " ").trim().to_string();
    if !label.is_empty() {
        let prefix = format!("{label}: ");
        if let Some(sh) = scan(&format!("{prefix}{value}")) {
            if let Some(rest) = sh.redacted.strip_prefix(&prefix) {
                if rest.trim() != value.trim() {
                    return Some(Shield {
                        kinds: sh.kinds,
                        redacted: rest.trim().to_string(),
                    });
                }
                return None;
            }
        }
    }
    scan(value)
}

/// Run the value through `parda redact`. Returns Some when PII was found.
pub fn scan(value: &str) -> Option<Shield> {
    if !enabled() {
        return None;
    }
    let out = Command::new(bin())
        .arg("redact")
        .arg("--")
        .arg(value)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let red = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if red.is_empty() || red == value.trim() {
        return None;
    }
    let mut kinds = vec![];
    let mut rest = red.as_str();
    while let Some(i) = rest.find('[') {
        let after = &rest[i + 1..];
        let Some(j) = after.find(']') else { break };
        let tag = &after[..j];
        let kind = tag
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end_matches('_');
        if !kind.is_empty()
            && kind.chars().all(|c| c.is_ascii_uppercase() || c == '_')
            && !kinds.contains(&kind.to_string())
        {
            kinds.push(kind.to_string());
        }
        rest = &after[j + 1..];
    }
    Some(Shield {
        kinds,
        redacted: red,
    })
}

/// Replaces every raw PII value known to the memory with its Parda-redacted form.
///
/// Used at every boundary where data leaves for a cloud agent (MCP tool results,
/// non-console HTTP responses). It scrubs *all* strings: values, reasons, notes,
/// lineage, dependents and the raw JSON kept in audit events, so a raw value can
/// never leak through a derived field.
pub struct Redactor {
    pairs: Vec<(String, String)>,
}

impl Redactor {
    /// Load the (raw → redacted) pairs of every PII-flagged fact.
    pub fn load(c: &rusqlite::Connection) -> crate::db::Res<Redactor> {
        let mut st = c.prepare(
            "SELECT DISTINCT value, redacted FROM facts WHERE redacted IS NOT NULL AND value <> redacted",
        )?;
        let mut pairs = vec![];
        for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (raw, red) = row?;
            Self::push(&mut pairs, raw, red);
        }
        Ok(Self::finish(pairs))
    }

    /// Build from explicit pairs (tests).
    pub fn from_pairs<I: IntoIterator<Item = (String, String)>>(it: I) -> Redactor {
        let mut pairs = vec![];
        for (raw, red) in it {
            Self::push(&mut pairs, raw, red);
        }
        Self::finish(pairs)
    }

    fn push(pairs: &mut Vec<(String, String)>, raw: String, red: String) {
        if raw.trim().is_empty() {
            return;
        }
        // The JSON-escaped spelling too, as stored inside audit-event input.
        let esc = |s: &str| {
            let j = serde_json::to_string(s).unwrap_or_default();
            j[1..j.len() - 1].to_string()
        };
        let (er, ed) = (esc(&raw), esc(&red));
        if er != raw {
            pairs.push((er, ed));
        }
        pairs.push((raw, red));
    }

    fn finish(mut pairs: Vec<(String, String)>) -> Redactor {
        pairs.sort_by_key(|p| std::cmp::Reverse(p.0.len()));
        pairs.dedup();
        Redactor { pairs }
    }

    /// True when there is nothing to redact.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// Scrub one string.
    pub fn text(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (raw, red) in &self.pairs {
            if out.contains(raw.as_str()) {
                out = out.replace(raw.as_str(), red);
            }
        }
        out
    }

    /// Scrub every string inside a JSON value, recursively.
    pub fn value(&self, v: &mut serde_json::Value) {
        if self.is_empty() {
            return;
        }
        match v {
            serde_json::Value::String(s) => *s = self.text(s),
            serde_json::Value::Array(a) => a.iter_mut().for_each(|x| self.value(x)),
            serde_json::Value::Object(o) => o.values_mut().for_each(|x| self.value(x)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Redactor;
    use serde_json::json;

    #[test]
    fn scrubs_every_string_including_escaped_json() {
        let r = Redactor::from_pairs([
            ("ravi@x.com".to_string(), "[EMAIL_1]".to_string()),
            (
                "say \"hi\" 9876543210".to_string(),
                "say \"hi\" [PHONE_1]".to_string(),
            ),
        ]);
        let mut v = json!({
            "fact": {"value": "ravi@x.com", "reason": "'ravi@x.com' replaces 'old'"},
            "lineage": [{"value": "ravi@x.com"}],
            "events": [{"input": "{\"value\":\"say \\\"hi\\\" 9876543210\"}"}],
            "n": 3
        });
        r.value(&mut v);
        let s = v.to_string();
        assert!(
            !s.contains("ravi@x.com") && !s.contains("9876543210"),
            "{s}"
        );
        assert_eq!(v["fact"]["value"], "[EMAIL_1]");
        assert_eq!(v["n"], 3);
    }
}
