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
