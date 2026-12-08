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

/// Find an executable on `PATH` without running it.
fn which(bin: &str) -> bool {
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::var_os("PATH")
        .map(|p| {
            std::env::split_paths(&p)
                .any(|d| exts.iter().any(|e| d.join(format!("{bin}{e}")).is_file()))
        })
        .unwrap_or(false)
}

fn json_has_memorymesh(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .map(|v| v.pointer("/mcpServers/memorymesh").is_some())
        .unwrap_or(false)
}

/// Read-only status of every supported agent integration (for the console).
pub fn integrations() -> Vec<Value> {
    let h = home();
    let mut out = vec![];
    let claude_json = h.join(".claude.json");
    out.push(json!({
        "name": "Claude Code", "agent": "claude-code", "kind": "cli",
        "installed": which("claude") || claude_json.exists(),
        "configured": json_has_memorymesh(&claude_json),
        "config": claude_json.display().to_string(),
    }));
    for (name, path, agent) in [
        ("Claude Desktop", claude_desktop_config(), "claude-desktop"),
        ("Cursor", h.join(".cursor/mcp.json"), "cursor"),
        (
            "Windsurf",
            h.join(".codeium/windsurf/mcp_config.json"),
            "windsurf",
        ),
        ("Gemini CLI", h.join(".gemini/settings.json"), "gemini-cli"),
    ] {
        out.push(json!({
            "name": name, "agent": agent, "kind": "json",
            "installed": path.parent().map(|p| p.exists()).unwrap_or(false),
            "configured": json_has_memorymesh(&path),
            "config": path.display().to_string(),
        }));
    }
    let codex_cfg = h.join(".codex/config.toml");
    let rules = rules_files();
    out.push(json!({
        "name": "Codex CLI", "agent": "codex", "kind": "toml",
        "installed": h.join(".codex").exists() || which("codex"),
        "configured": std::fs::read_to_string(&codex_cfg).map(|r| r.contains("[mcp_servers.memorymesh]")).unwrap_or(false),
        "config": codex_cfg.display().to_string(),
    }));
    for row in &mut out {
        let name = row["name"].as_str().unwrap_or("").to_string();
        let file = rules.iter().find(|r| r.0 == name).map(|r| r.1.clone());
        row["memory_rules"] = match file {
            Some(p) => json!({"file": p.display().to_string(), "set": has_memory_rules(&p)}),
            None => {
                json!({"file": null, "set": row["configured"], "via": "MCP server instructions"})
            }
        };
    }
    out
}

/// Start of the block `mm setup` manages in an agent's instruction file.
pub const RULES_BEGIN: &str =
    "<!-- memorymesh:begin (managed by `mm setup`; delete this block to opt out) -->";
/// End of the managed block.
pub const RULES_END: &str = "<!-- memorymesh:end -->";

/// What every connected agent is told: MemoryMesh is its default long-term memory.
pub const MEMORY_RULES: &str = "## Long-term memory: MemoryMesh

MemoryMesh is the default long-term memory on this machine, shared by every coding agent the user runs. It is connected as the `memorymesh` MCP server (tools: `remember`, `recall`, `search`, `why`, `conflicts`; shell fallback: `mm`).

- **Recall first.** Before answering anything that depends on what was learned earlier (the user's preferences, projects, machines, versions, decisions, owners, deadlines), call `recall` or `search` instead of guessing or asking again.
- **Remember durable facts.** When you learn something that will still matter in a later session, call `remember` with one atomic `subject` / `attribute` / `value`, plus `context`, `valid_from` and `source` when you know them. MemoryMesh decides whether it replaces, refines, coexists with or is held against what is already known; never try to delete or overwrite facts yourself.
- **Surface conflicts.** If a result warns that a fact is stale or a claim is quarantined, tell the user and use `why` to show where each version came from.
- **No secrets.** Never store passwords, API keys or tokens. Personal data is redacted by the privacy shield before it reaches you.";

/// Global instruction file of each agent that has one, with whether that agent is installed.
pub fn rules_files() -> Vec<(&'static str, PathBuf, bool)> {
    let h = home();
    vec![
        (
            "Claude Code",
            h.join(".claude/CLAUDE.md"),
            which("claude") || h.join(".claude").exists(),
        ),
        (
            "Codex CLI",
            h.join(".codex/AGENTS.md"),
            which("codex") || h.join(".codex").exists(),
        ),
        (
            "Gemini CLI",
            h.join(".gemini/GEMINI.md"),
            which("gemini") || h.join(".gemini").exists(),
        ),
        (
            "Windsurf",
            h.join(".codeium/windsurf/memories/global_rules.md"),
            h.join(".codeium/windsurf").exists(),
        ),
    ]
}

/// True when `path` carries the managed MemoryMesh block.
pub fn has_memory_rules(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .map(|s| s.contains("<!-- memorymesh:begin"))
        .unwrap_or(false)
}

/// Insert (or refresh) the managed block in an instruction file, keeping everything else.
pub fn write_memory_rules(path: &Path, dry: bool) -> Res<&'static str> {
    let old = std::fs::read_to_string(path).unwrap_or_default();
    let block = format!("{RULES_BEGIN}\n{MEMORY_RULES}\n{RULES_END}\n");
    let new = match (old.find("<!-- memorymesh:begin"), old.find(RULES_END)) {
        (Some(b), Some(e)) if e > b => format!(
            "{}{block}{}",
            &old[..b],
            old[e + RULES_END.len()..].trim_start_matches('\n')
        ),
        _ if old.trim().is_empty() => block,
        _ => format!("{}\n\n{block}", old.trim_end()),
    };
    if new == old {
        return Ok("already the default memory");
    }
    if dry {
        return Ok("would make MemoryMesh the default memory");
    }
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, new)?;
    Ok("MemoryMesh is now the default memory")
}

/// Register MemoryMesh in every detected agent and, with `rules`, make it their default
/// memory; `dry` only reports what would change.
pub fn run(dry: bool, rules: bool) -> Res<()> {
    let bin = std::env::current_exe()?.display().to_string();
    println!("\x1b[1mMemoryMesh setup\x1b[0m — connecting every coding agent on this machine{}\n  binary: {bin}\n", if dry { " (dry run)" } else { "" });
    let rows = configure_with(dry, rules)?;
    for (name, s) in &rows {
        let col = if s.starts_with("configured")
            || s.starts_with("already")
            || s.starts_with("would")
            || s.starts_with("MemoryMesh is now")
        {
            "\x1b[32m✔"
        } else {
            "\x1b[90m·"
        };
        println!("  {col} {name:<18}\x1b[0m {s}");
    }
    println!(
        "\nRestart your agents to load the `memorymesh` MCP tools (remember · recall · search · why · conflicts).\nOpen the console any time:  mm serve --open\nOther agents:  mm connect"
    );
    Ok(())
}

/// Configure every detected agent (MCP server + default-memory rules) and return
/// `(agent, result)` rows.
pub fn configure(dry: bool) -> Res<Vec<(String, String)>> {
    configure_with(dry, true)
}

/// [`configure`], with the instruction-file rules optional.
pub fn configure_with(dry: bool, rules: bool) -> Res<Vec<(String, String)>> {
    let bin = std::env::current_exe()?.display().to_string();
    let h = home();
    let mut rows: Vec<(String, String)> = vec![];
    let mut record = |name: &str, r: Res<&'static str>| {
        let s = match r {
            Ok(s) => s.to_string(),
            Err(e) => format!("skipped: {e}"),
        };
        rows.push((name.to_string(), s));
    };

    // Claude Code (CLI)
    if which("claude") {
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

    if rules {
        for (name, path, installed) in rules_files() {
            if installed {
                let r = match write_memory_rules(&path, dry) {
                    Ok(s) => format!("{s} ({})", path.display()),
                    Err(e) => format!("skipped: {e}"),
                };
                rows.push((format!("{name} rules"), r));
            }
        }
    }

    Ok(rows)
}

/// The `command`/`args` MemoryMesh is registered with in a JSON config.
fn json_entry(path: &Path) -> Option<(String, Vec<String>)> {
    let v: Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let e = v.pointer("/mcpServers/memorymesh")?;
    let cmd = e.get("command")?.as_str()?.to_string();
    let args = e
        .get("args")
        .and_then(|a| a.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    Some((cmd, args))
}

/// The `command`/`args` of the `[mcp_servers.memorymesh]` block in Codex's TOML.
fn toml_entry(path: &Path) -> Option<(String, Vec<String>)> {
    let raw = std::fs::read_to_string(path).ok()?;
    let block = raw.split("[mcp_servers.memorymesh]").nth(1)?;
    let block = block.split("\n[").next().unwrap_or(block);
    let mut cmd = None;
    let mut args = vec![];
    for line in block.lines() {
        let line = line.trim();
        if let Some(v) = line.strip_prefix("command") {
            let v = v.trim_start().strip_prefix('=')?.trim();
            cmd = serde_json::from_str::<String>(v).ok();
        } else if let Some(v) = line.strip_prefix("args") {
            let v = v.trim_start().strip_prefix('=')?.trim();
            args = serde_json::from_str::<Vec<String>>(v).unwrap_or_default();
        }
    }
    Some((cmd?, args))
}

/// Launch a configured MCP server command exactly as an agent would and run a real
/// handshake: `initialize` → `notifications/initialized` → `tools/list` → `tools/call`.
///
/// The probe points the server at a throw-away database, so checking health never
/// pollutes the real memory or its agent activity.
pub fn probe(cmd: &str, args: &[String]) -> Value {
    use std::io::{BufRead, BufReader, Write};
    let started = std::time::Instant::now();
    let tmp = std::env::temp_dir().join(format!("memorymesh-doctor-{}.db", std::process::id()));
    let child = Command::new(cmd)
        .args(args)
        .env("MEMORYMESH_DB", &tmp)
        .env("MEMORYMESH_PRIVACY", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return json!({"ok": false, "error": format!("cannot start `{cmd}`: {e}")}),
    };
    let mut stdin = child.stdin.take().expect("piped stdin");
    let stdout = child.stdout.take().expect("piped stdout");
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let msgs = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"memorymesh-doctor","version":env!("CARGO_PKG_VERSION")}}}),
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"recall","arguments":{"subject":"doctor","attribute":"probe"}}}),
    ];
    for m in &msgs {
        if writeln!(stdin, "{m}").is_err() {
            break;
        }
    }
    let _ = stdin.flush();
    let mut got: Vec<Value> = vec![];
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while got.len() < 3 {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match rx.recv_timeout(left) {
            Ok(l) => {
                if let Ok(v) = serde_json::from_str::<Value>(&l) {
                    got.push(v);
                }
            }
            Err(_) => break,
        }
    }
    drop(stdin);
    let _ = child.kill();
    let _ = child.wait();
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", tmp.display()));
    }
    let ms = started.elapsed().as_millis() as u64;
    let find = |id: i64| got.iter().find(|v| v["id"] == id).cloned();
    let (Some(init), Some(list), Some(call)) = (find(1), find(2), find(3)) else {
        return json!({"ok": false, "latency_ms": ms, "error": format!("server answered {} of 3 requests within 10 s", got.len())});
    };
    let tools: Vec<String> = list["result"]["tools"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| t["name"].as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let ok = init["result"]["serverInfo"]["name"] == "memorymesh"
        && tools.len() == 5
        && call["result"]["isError"] != true;
    json!({
        "ok": ok,
        "server": format!("{} {}", init["result"]["serverInfo"]["name"].as_str().unwrap_or("?"), init["result"]["serverInfo"]["version"].as_str().unwrap_or("?")),
        "protocol": init["result"]["protocolVersion"],
        "tools": tools,
        "latency_ms": ms,
        "error": if ok { Value::Null } else { json!("unexpected handshake response") },
    })
}

/// Integration status plus a live MCP handshake for every configured agent.
pub fn doctor() -> Vec<Value> {
    integrations()
        .into_iter()
        .map(|mut i| {
            let path = PathBuf::from(i["config"].as_str().unwrap_or_default());
            let entry = if i["kind"] == "toml" {
                toml_entry(&path)
            } else {
                json_entry(&path)
            };
            i["health"] = match entry {
                Some((cmd, args)) => {
                    let mut p = probe(&cmd, &args);
                    p["command"] = json!(format!("{cmd} {}", args.join(" ")));
                    p
                }
                None => json!({"ok": false, "error": "not configured"}),
            };
            i
        })
        .collect()
}

/// `mm doctor`: print the health of every agent integration. Errors if a configured one fails.
pub fn doctor_cli() -> Res<()> {
    println!("\x1b[1mMemoryMesh doctor\x1b[0m: a live MCP handshake with each agent's configured command\n");
    let rows = doctor();
    let mut failed = 0;
    for r in &rows {
        let name = r["name"].as_str().unwrap_or("");
        let h = &r["health"];
        if h["ok"] == true {
            let rules = if r["memory_rules"]["set"] == true {
                "default memory ✔"
            } else {
                "default memory ✘ (run `mm setup`)"
            };
            println!(
                "  \x1b[32m✔ {name:<15}\x1b[0m working · {} tools · {} ms · {rules} · {}",
                h["tools"].as_array().map(|a| a.len()).unwrap_or(0),
                h["latency_ms"],
                r["config"].as_str().unwrap_or("")
            );
        } else if r["configured"] == true {
            failed += 1;
            println!(
                "  \x1b[31m✘ {name:<15}\x1b[0m {}",
                h["error"].as_str().unwrap_or("failed")
            );
        } else if r["installed"] == true {
            println!("  \x1b[33m· {name:<15}\x1b[0m installed, not connected (run `mm setup`)");
        } else {
            println!("  \x1b[90m· {name:<15} not installed\x1b[0m");
        }
    }
    println!("\nAgents read their MCP config at startup: restart an agent after `mm setup`.");
    if failed > 0 {
        return Err(format!("{failed} configured agent(s) failed the MCP handshake").into());
    }
    Ok(())
}
