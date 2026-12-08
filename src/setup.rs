//! `memorymesh setup` — register MemoryMesh as an MCP server in every coding agent
//! found on this machine (macOS, Linux, Windows). Existing configs are backed up
//! (`*.memorymesh.bak`) and merged, never overwritten.

use crate::db::Res;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn home() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

fn claude_desktop_config() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Claude/claude_desktop_config.json")
    } else if cfg!(windows) {
        std::env::var("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|_| home().join("AppData/Roaming"))
            .join("Claude/claude_desktop_config.json")
    } else {
        home().join(".config/Claude/claude_desktop_config.json")
    }
}

fn on_path(bin: &str) -> bool {
    Command::new(bin)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn backup(p: &Path) {
    if p.exists() {
        let mut b = p.as_os_str().to_owned();
        b.push(".memorymesh.bak");
        let _ = std::fs::copy(p, PathBuf::from(b));
    }
}

/// Merge {"mcpServers": {"memorymesh": {...}}} into a JSON config file.
fn json_agent(path: &Path, bin: &str, agent: &str, dry: bool) -> Res<&'static str> {
    let mut cfg: Value = if path.exists() {
        let raw = std::fs::read_to_string(path)?;
        if raw.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&raw).map_err(|e| {
                format!("{} is not valid JSON ({e}); left untouched", path.display())
            })?
        }
    } else {
        json!({})
    };
    if !cfg.is_object() {
        return Err(format!("{} is not a JSON object; left untouched", path.display()).into());
    }
    let entry = json!({"command": bin, "args": ["mcp", "--agent", agent]});
    let servers = cfg
        .as_object_mut()
        .unwrap()
        .entry("mcpServers")
        .or_insert_with(|| json!({}));
    if !servers.is_object() {
        return Err(format!(
            "{}: mcpServers is not an object; left untouched",
            path.display()
        )
        .into());
    }
    let state = if servers.get("memorymesh") == Some(&entry) {
        "already configured"
    } else {
        "configured"
    };
    if dry || state == "already configured" {
        return Ok(if dry { "would configure" } else { state });
    }
    servers
        .as_object_mut()
        .unwrap()
        .insert("memorymesh".into(), entry);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    backup(path);
    std::fs::write(path, serde_json::to_string_pretty(&cfg)? + "\n")?;
    Ok(state)
}

fn codex(path: &Path, bin: &str, dry: bool) -> Res<&'static str> {
    let raw = std::fs::read_to_string(path).unwrap_or_default();
    if raw.contains("[mcp_servers.memorymesh]") {
        return Ok("already configured");
    }
    if dry {
        return Ok("would configure");
    }
    backup(path);
    let bin_toml = bin.replace('\\', "\\\\");
    let block = format!("\n[mcp_servers.memorymesh]\ncommand = \"{bin_toml}\"\nargs = [\"mcp\", \"--agent\", \"codex\"]\n");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, raw + &block)?;
    Ok("configured")
}

/// Register MemoryMesh in every detected agent; `dry` only reports what would change.
pub fn run(dry: bool) -> Res<()> {
    let bin = std::env::current_exe()?.display().to_string();
    let h = home();
    println!("\x1b[1mMemoryMesh setup\x1b[0m — connecting every coding agent on this machine{}\n  binary: {bin}\n", if dry { " (dry run)" } else { "" });
    let mut rows: Vec<(String, String)> = vec![];
    let mut record = |name: &str, r: Res<&'static str>| {
        let s = match r {
            Ok(s) => s.to_string(),
            Err(e) => format!("skipped: {e}"),
        };
        rows.push((name.to_string(), s));
    };

    // Claude Code (CLI)
    if on_path("claude") {
        if dry {
            record("Claude Code", Ok("would configure"));
        } else {
            let out = Command::new("claude")
                .args([
                    "mcp",
                    "add",
                    "--scope",
                    "user",
                    "memorymesh",
                    "--",
                    &bin,
                    "mcp",
                    "--agent",
                    "claude-code",
                ])
                .output();
            record(
                "Claude Code",
                match out {
                    Ok(o) if o.status.success() => Ok("configured"),
                    Ok(o)
                        if String::from_utf8_lossy(&o.stderr).contains("already exists")
                            || String::from_utf8_lossy(&o.stdout).contains("already exists") =>
                    {
                        Ok("already configured")
                    }
                    Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string().into()),
                    Err(e) => Err(e.to_string().into()),
                },
            );
        }
    } else {
        record("Claude Code", Err("`claude` CLI not found".into()));
    }

    // JSON-config agents: only if the agent's config directory exists (= installed)
    let json_agents: Vec<(&str, PathBuf, &str)> = vec![
        ("Claude Desktop", claude_desktop_config(), "claude-desktop"),
        ("Cursor", h.join(".cursor/mcp.json"), "cursor"),
        (
            "Windsurf",
            h.join(".codeium/windsurf/mcp_config.json"),
            "windsurf",
        ),
        ("Gemini CLI", h.join(".gemini/settings.json"), "gemini-cli"),
    ];
    for (name, path, agent) in json_agents {
        if path.parent().map(|p| p.exists()).unwrap_or(false) {
            record(name, json_agent(&path, &bin, agent, dry));
        } else {
            record(name, Err("not installed".into()));
        }
    }

    // Codex CLI (TOML)
    let codex_dir = h.join(".codex");
    if codex_dir.exists() || on_path("codex") {
        record(
            "Codex CLI",
            codex(&codex_dir.join("config.toml"), &bin, dry),
        );
    } else {
        record("Codex CLI", Err("not installed".into()));
    }

    for (name, s) in &rows {
        let col =
            if s.starts_with("configured") || s.starts_with("already") || s.starts_with("would") {
                "\x1b[32m✔"
            } else {
                "\x1b[90m·"
            };
        println!("  {col} {name:<15}\x1b[0m {s}");
    }
    println!(
        "\nRestart your agents to load the `memorymesh` MCP tools (remember · recall · search · why · conflicts).\nOpen the console any time:  memorymesh serve --open\nOther agents:  memorymesh connect"
    );
    Ok(())
}
