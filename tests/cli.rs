//! End-to-end tests of the real `memorymesh` and `mm` binaries.

use serde_json::Value;
use std::path::PathBuf;
use std::process::{Command, Output};

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("memorymesh-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(bin: &str, dir: &PathBuf, args: &[&str]) -> Output {
    Command::new(bin)
        .args(args)
        .env("MEMORYMESH_DB", dir.join("mesh.db"))
        .env("MEMORYMESH_PRIVACY", "off")
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .env("APPDATA", dir)
        .output()
        .unwrap()
}

fn ok(o: &Output) -> String {
    assert!(
        o.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

const MM: &str = env!("CARGO_BIN_EXE_mm");
const MEMORYMESH: &str = env!("CARGO_BIN_EXE_memorymesh");

#[test]
fn demo_then_query_with_both_binaries() {
    let d = tmp("demo");
    let out = ok(&run(MEMORYMESH, &d, &["demo", "--fresh"]));
    for v in [
        "NEW",
        "DUPLICATE",
        "MODIFY",
        "REPLACE",
        "COEXIST",
        "BACKFILL",
        "QUARANTINE",
        "CASCADE",
        "REJECT",
        "PROMOTE",
    ] {
        assert!(out.contains(v), "demo output lacks {v}");
    }
    // `mm` is the same tool on the same database
    let j: Value = serde_json::from_str(&ok(&run(
        MM,
        &d,
        &[
            "recall",
            "server_a",
            "python_version",
            "-c",
            "prod",
            "--json",
        ],
    )))
    .unwrap();
    assert_eq!(j["answers"][0]["fact"]["value"], "3.12.4");
    let j: Value = serde_json::from_str(&ok(&run(
        MM,
        &d,
        &[
            "recall",
            "server_a",
            "python_version",
            "-c",
            "prod",
            "--as-of",
            "2026-02-01",
            "--json",
        ],
    )))
    .unwrap();
    assert_eq!(j["answers"][0]["fact"]["value"], "3.10");
    let why = ok(&run(MM, &d, &["why", "3"]));
    assert!(why.contains("provenance") && why.contains("lineage"));
    assert!(ok(&run(MM, &d, &["conflicts"])).contains("quarantined"));
    assert!(ok(&run(MM, &d, &["agents"])).contains("Learned source trust"));
    assert!(ok(&run(MM, &d, &["log", "-l", "5"])).lines().count() == 5);
    let stats: Value = serde_json::from_str(&ok(&run(MM, &d, &["stats"]))).unwrap();
    assert!(stats["facts"].as_i64().unwrap() >= 20);
    assert!(ok(&run(MM, &d, &["facts", "--all"])).contains("historical"));
    assert!(ok(&run(MM, &d, &["search", "hyderabad"])).contains("user_ravi.city@global"));
}

#[test]
fn remember_json_and_errors() {
    let d = tmp("remember");
    let j: Value = serde_json::from_str(&ok(&run(
        MM,
        &d,
        &[
            "--agent",
            "my-agent",
            "remember",
            "srv",
            "py",
            "3.12",
            "-c",
            "prod",
            "-s",
            "ops",
            "-t",
            "0.9",
            "--at",
            "2026-01-01",
            "--json",
        ],
    )))
    .unwrap();
    assert_eq!(j["verdict"], "NEW");
    let j: Value = serde_json::from_str(&ok(&run(
        MM,
        &d,
        &[
            "remember",
            "srv",
            "py",
            "3.13",
            "-c",
            "prod",
            "-s",
            "ops",
            "--at",
            "2026-02-01",
            "--json",
        ],
    )))
    .unwrap();
    assert_eq!(j["verdict"], "REPLACE");
    assert_eq!(j["superseded"], 1);
    // bad input → non-zero exit with a clear message
    let bad = run(MM, &d, &["remember", "srv", "py", "x", "--at", "someday"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("cannot parse time"));
    assert!(
        !run(MM, &d, &["reset"]).status.success(),
        "reset needs --yes"
    );
    ok(&run(MM, &d, &["reset", "--yes"]));
    assert!(
        ok(&run(MM, &d, &["facts"])).lines().count() == 1,
        "only the header remains"
    );
}

#[test]
fn setup_detects_and_configures_agents_safely() {
    let d = tmp("setup");
    // pretend Cursor and Gemini CLI are installed, with an existing user config to preserve
    std::fs::create_dir_all(d.join(".cursor")).unwrap();
    std::fs::write(
        d.join(".cursor/mcp.json"),
        r#"{"mcpServers":{"other":{"command":"x"}},"keep":1}"#,
    )
    .unwrap();
    std::fs::create_dir_all(d.join(".gemini")).unwrap();

    let dry = ok(&run(MM, &d, &["setup", "--dry-run"]));
    assert!(dry.contains("would configure"));
    assert!(
        !std::fs::read_to_string(d.join(".cursor/mcp.json"))
            .unwrap()
            .contains("memorymesh"),
        "dry run writes nothing"
    );

    ok(&run(MM, &d, &["setup"]));
    let cursor: Value =
        serde_json::from_str(&std::fs::read_to_string(d.join(".cursor/mcp.json")).unwrap())
            .unwrap();
    assert_eq!(cursor["mcpServers"]["memorymesh"]["args"][0], "mcp");
    assert_eq!(
        cursor["mcpServers"]["other"]["command"], "x",
        "existing servers preserved"
    );
    assert_eq!(cursor["keep"], 1, "unrelated settings preserved");
    assert!(
        d.join(".cursor/mcp.json.memorymesh.bak").exists(),
        "backup written"
    );
    let gemini: Value =
        serde_json::from_str(&std::fs::read_to_string(d.join(".gemini/settings.json")).unwrap())
            .unwrap();
    assert!(gemini["mcpServers"]["memorymesh"].is_object());
    // idempotent
    assert!(ok(&run(MM, &d, &["setup"])).contains("already configured"));
}

#[test]
fn connect_prints_instructions_for_every_agent() {
    let d = tmp("connect");
    let out = ok(&run(MM, &d, &["connect"]));
    for k in ["Claude Code", "Claude Desktop", "Codex", "CLI", "HTTP"] {
        assert!(out.contains(k), "missing {k}");
    }
}

#[test]
fn mcp_over_real_stdio() {
    use std::io::Write;
    let d = tmp("mcp");
    let mut child = Command::new(MM)
        .args(["mcp", "--agent", "stdio-test"])
        .env("MEMORYMESH_DB", d.join("mesh.db"))
        .env("MEMORYMESH_PRIVACY", "off")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let msgs = [
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"x"}}}"#,
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"remember","arguments":{"subject":"a","attribute":"b","value":"c"}}}"#,
        "not json",
    ];
    {
        let mut stdin = child.stdin.take().unwrap();
        for m in msgs {
            writeln!(stdin, "{m}").unwrap();
        }
    }
    let out = child.wait_with_output().unwrap();
    let lines: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 3, "notification gets no response");
    assert_eq!(lines[0]["id"], 1);
    assert!(lines[1]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("NEW"));
    assert_eq!(lines[2]["error"]["code"], -32700);
    let agents = ok(&run(MM, &d, &["agents"]));
    assert!(agents.contains("stdio-test"));
}
