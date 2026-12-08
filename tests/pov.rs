//! The same system seen from different points of view: every agent client, an
//! adversary, a privacy auditor, an operator running many agents at once, a
//! reviewer resolving conflicts, and an upgrade from an older database.

mod common;
use common::*;
use memorymesh::db;
use memorymesh::engine::{self, Claim, Verdict};
use memorymesh::mcp::{self, Session};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn rpc(c: &rusqlite::Connection, s: &mut Session, id: i64, method: &str, params: Value) -> Value {
    mcp::handle(
        c,
        s,
        &json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
    )
    .unwrap()
}
fn tool(c: &rusqlite::Connection, s: &mut Session, name: &str, args: Value) -> (bool, String) {
    let r = rpc(c, s, 9, "tools/call", json!({"name":name,"arguments":args}));
    (
        r["result"]["isError"].as_bool().unwrap_or(false),
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    )
}

// ---------------------------------------------------------------- every agent

#[test]
fn every_agent_client_and_protocol_version_works() {
    let clients = [
        ("claude-code", "2025-06-18"),
        ("claude-ai", "2024-11-05"),
        ("cursor-vscode", "2025-03-26"),
        ("windsurf", "2025-03-26"),
        ("gemini-cli-mcp-client", "2025-06-18"),
        ("codex-mcp-client", "2025-06-18"),
        ("some-future-agent", "2099-01-01"),
    ];
    let c = mem();
    for (i, (name, pv)) in clients.iter().enumerate() {
        let mut s = Session::new(None);
        let init = rpc(
            &c,
            &mut s,
            1,
            "initialize",
            json!({"protocolVersion":pv,"clientInfo":{"name":name,"version":"1"},"capabilities":{}}),
        );
        assert_eq!(init["result"]["protocolVersion"], *pv, "{name}");
        assert!(init["result"]["capabilities"]["tools"].is_object());
        assert_eq!(s.agent, *name);
        let tools = rpc(&c, &mut s, 2, "tools/list", json!({}));
        assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 5);
        let (err, t) = tool(
            &c,
            &mut s,
            "remember",
            json!({"subject":"shared","attribute":format!("note_{i}"),"value":"hello","source":name}),
        );
        assert!(!err, "{name}: {t}");
        let (err, t) = tool(
            &c,
            &mut s,
            "recall",
            json!({"subject":"shared","attribute":format!("note_{i}")}),
        );
        assert!(!err && t.contains("hello"), "{name}: {t}");
    }
    let agents = db::agents(&c).unwrap();
    for (name, _) in clients {
        assert!(
            agents.iter().any(|a| a.name == name && a.channel == "mcp"),
            "{name} not registered"
        );
    }
}

#[test]
fn agents_disagree_and_memory_resolves_it_with_provenance() {
    let c = mem();
    let say = |agent: &str, v: &str, at: &str, src: &str, t: f64| {
        engine::remember(
            &c,
            &cl("api", "version", v, "prod", at, src, t),
            agent,
            "mcp",
        )
        .unwrap()
    };
    assert_eq!(
        say("claude-code", "1.0", "2026-01-01", "deploy-log", 0.9).verdict,
        Verdict::New
    );
    assert_eq!(
        say("cursor", "1.1", "2026-02-01", "release-notes", 0.85).verdict,
        Verdict::Replace
    );
    let q = say("codex", "0.9", "2026-02-15", "old-chat", 0.3);
    assert_eq!(q.verdict, Verdict::Quarantine);
    // an independent second source agreeing with the held claim promotes it
    let p = say("gemini-cli", "0.9", "2026-02-20", "rollback-ticket", 0.8);
    assert_eq!(p.verdict, Verdict::Replace);
    assert_eq!(p.promoted, vec![q.fact_id]);
    let lin = lineage(&c, "api", "version", "prod");
    let who: Vec<(&str, &str)> = lin
        .iter()
        .map(|f| (f.value.as_str(), f.agent.as_str()))
        .collect();
    assert!(
        who.contains(&("1.0", "claude-code"))
            && who.contains(&("1.1", "cursor"))
            && who.contains(&("0.9", "codex"))
            && who.contains(&("0.9", "gemini-cli"))
    );
    let cur: Vec<_> = lin.iter().filter(|f| f.status == "current").collect();
    assert_eq!(cur.len(), 1);
    assert_eq!(cur[0].value, "0.9");
}

// --------------------------------------------------------------- MCP robustness

#[test]
fn mcp_server_survives_bad_clients() {
    let c = mem();
    let mut s = Session::new(Some("robust".into()));
    let r = rpc(&c, &mut s, 1, "no/such/method", json!({}));
    assert_eq!(r["error"]["code"], -32601);
    let r = mcp::handle(
        &c,
        &mut s,
        &json!({"jsonrpc":"2.0","id":"str-id","method":"ping"}),
    )
    .unwrap();
    assert_eq!(r["id"], "str-id", "string ids are echoed");
    assert!(mcp::handle(
        &c,
        &mut s,
        &json!({"jsonrpc":"2.0","method":"notifications/cancelled"})
    )
    .is_none());
    let (err, t) = tool(&c, &mut s, "remember", json!({"subject":"x"}));
    assert!(err, "{t}");
    let (err, _) = tool(&c, &mut s, "why", json!({"fact_id":"seven"}));
    assert!(err);
    let (err, _) = tool(&c, &mut s, "nope", json!({}));
    assert!(err);
    let r = rpc(&c, &mut s, 3, "tools/call", json!({}));
    assert_eq!(
        r["result"]["isError"], true,
        "missing tool name is an in-band error"
    );
    let (err, t) = tool(&c, &mut s, "search", json!({"query":""}));
    assert!(!err, "{t}");
}

#[test]
fn mcp_stdio_handles_batches_crlf_and_garbage() {
    let dir = std::env::temp_dir().join(format!("mm-pov-stdio-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut p = Command::new(env!("CARGO_BIN_EXE_mm"))
        .args(["mcp", "--agent", "stdio-test"])
        .env("MEMORYMESH_DB", dir.join("m.db"))
        .env("MEMORYMESH_PRIVACY", "off")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = p.stdin.take().unwrap();
    let mut out = BufReader::new(p.stdout.take().unwrap());
    let mut send = |line: &str| stdin.write_all(line.as_bytes()).unwrap();
    let mut recv = || {
        let mut l = String::new();
        out.read_line(&mut l).unwrap();
        serde_json::from_str::<Value>(&l).unwrap()
    };
    send("{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\"}}\r\n");
    assert_eq!(recv()["id"], 1, "CRLF line endings accepted");
    send("\n   \n");
    send("this is not json\n");
    assert_eq!(
        recv()["error"]["code"],
        -32700,
        "parse error reported, server keeps running"
    );
    send("[{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"},{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"},{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/list\"}]\n");
    let b = recv();
    let arr = b.as_array().expect("batch answered with an array");
    assert_eq!(arr.len(), 2, "notifications get no response");
    assert_eq!(arr[0]["id"], 2);
    assert_eq!(arr[1]["result"]["tools"].as_array().unwrap().len(), 5);
    send("{\"jsonrpc\":\"2.0\",\"id\":4,\"method\":\"tools/call\",\"params\":{\"name\":\"remember\",\"arguments\":{\"subject\":\"s\",\"attribute\":\"a\",\"value\":\"v\"}}}\n");
    assert!(recv()["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .starts_with("NEW"));
    drop(stdin);
    assert!(p.wait().unwrap().success(), "clean exit on EOF");
}

// ---------------------------------------------------------------- adversary

#[test]
fn hostile_and_unusual_input_is_stored_literally() {
    let c = mem();
    let values = [
        "'; DROP TABLE facts; --",
        "<script>alert(1)</script>",
        "Robert'); DELETE FROM events;--",
        "emoji 🚀🔥 and ünïcödé",
        "مرحبا بالعالم",
        "line1\nline2\ttab",
        "  padded  ",
        "%s %n {{template}} ${env}",
    ];
    for (i, v) in values.iter().enumerate() {
        let o = put(
            &c,
            cl(
                "weird",
                &format!("v{i}"),
                v,
                "global",
                "2026-01-01",
                "fuzz",
                0.9,
            ),
        );
        assert_eq!(get(&c, o.fact_id).value, v.trim(), "value {i} round-trips");
    }
    let big = "x".repeat(100_000);
    let o = put(
        &c,
        cl("weird", "big", &big, "global", "2026-01-01", "fuzz", 0.9),
    );
    assert_eq!(get(&c, o.fact_id).value.len(), 100_000);
    // identifiers with injection payloads are normalised, never executed
    let o = put(
        &c,
        cl(
            "a'; DROP TABLE facts;--",
            "b",
            "1",
            "global",
            "2026-01-01",
            "fuzz",
            0.9,
        ),
    );
    assert!(get(&c, o.fact_id).subject.contains("drop_table_facts"));
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM facts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, values.len() as i64 + 2, "tables intact");
}

#[test]
fn invalid_times_and_trust_are_rejected_cleanly() {
    let c = mem();
    for at in ["yesterday-ish", "2026-13-45", "not a date"] {
        assert!(
            engine::remember(&c, &cl("t", "a", "1", "global", at, "s", 0.9), "x", "test").is_err(),
            "{at}"
        );
    }
    for t in [-0.1, 1.5, f64::NAN] {
        assert!(
            engine::remember(
                &c,
                &cl("t", "a", "1", "global", "2026-01-01", "s", t),
                "x",
                "test"
            )
            .is_err(),
            "{t}"
        );
    }
    // timezone offsets are normalised to UTC
    let o = put(
        &c,
        cl(
            "tz",
            "a",
            "1",
            "global",
            "2026-01-01T05:30:00+05:30",
            "s",
            0.9,
        ),
    );
    assert_eq!(get(&c, o.fact_id).valid_from, "2026-01-01T00:00:00Z");
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1, "rejected input leaves no trace");
}

#[test]
fn replaying_the_same_claim_never_inflates_confidence() {
    let c = mem();
    let first = put(
        &c,
        cl("r", "a", "1", "global", "2026-01-01", "same-src", 0.6),
    );
    for _ in 0..100 {
        let o = put(
            &c,
            cl("r", "a", "1", "global", "2026-01-01", "same-src", 0.6),
        );
        assert_eq!(o.verdict, Verdict::Duplicate);
    }
    let f = get(&c, first.fact_id);
    assert_eq!(
        f.corroborations, 0,
        "repetition by one source is not evidence"
    );
    assert!((f.confidence - 0.6).abs() < 1e-9);
    assert_eq!(lineage(&c, "r", "a", "global").len(), 1);
}

// ---------------------------------------------------------------- privacy auditor

#[test]
fn raw_pii_never_reaches_an_mcp_agent() {
    let c = mem();
    put(
        &c,
        cl(
            "ravi",
            "email",
            "ravi@old.example",
            "global",
            "2026-01-01",
            "hr",
            0.9,
        ),
    );
    put(
        &c,
        cl(
            "ravi",
            "email",
            "ravi@new.example",
            "global",
            "2026-03-01",
            "hr",
            0.9,
        ),
    );
    put(
        &c,
        cl(
            "ravi",
            "email",
            "ravi@rumor.example",
            "global",
            "2026-04-01",
            "gossip",
            0.1,
        ),
    );
    // what Parda records at ingest (simulated so the test runs without Parda)
    c.execute_batch(
        "UPDATE facts SET pii='EMAIL', redacted='[EMAIL_1]' WHERE value='ravi@old.example';
         UPDATE facts SET pii='EMAIL', redacted='[EMAIL_2]' WHERE value='ravi@new.example';
         UPDATE facts SET pii='EMAIL', redacted='[EMAIL_3]' WHERE value='ravi@rumor.example';",
    )
    .unwrap();
    let mut s = Session::new(Some("cloud-agent".into()));
    let ids: Vec<i64> = lineage(&c, "ravi", "email", "global")
        .iter()
        .map(|f| f.id)
        .collect();
    let mut outputs = vec![
        tool(
            &c,
            &mut s,
            "recall",
            json!({"subject":"ravi","attribute":"email"}),
        )
        .1,
        tool(&c, &mut s, "search", json!({"query":"ravi"})).1,
        tool(&c, &mut s, "conflicts", json!({})).1,
    ];
    for id in ids {
        outputs.push(tool(&c, &mut s, "why", json!({"fact_id": id})).1);
    }
    for o in &outputs {
        for raw in ["ravi@old.example", "ravi@new.example", "ravi@rumor.example"] {
            assert!(!o.contains(raw), "raw PII leaked to the agent:\n{o}");
        }
    }
    assert!(outputs.iter().any(|o| o.contains("[EMAIL_2]")));
    // locally the raw value is still there, so conflict detection stays exact
    let o = put(
        &c,
        cl(
            "ravi",
            "email",
            "ravi@new.example",
            "global",
            "2026-03-02",
            "crm",
            0.9,
        ),
    );
    assert_eq!(o.verdict, Verdict::Duplicate);
}

// ---------------------------------------------------------------- operator

#[test]
fn many_agents_writing_concurrently_lose_nothing() {
    let dir = std::env::temp_dir().join(format!("mm-pov-conc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("c.db");
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
    }
    std::env::set_var("MEMORYMESH_PRIVACY", "off");
    db::open_at(&path).unwrap();
    let threads: Vec<_> = (0..6)
        .map(|t| {
            let path = path.clone();
            std::thread::spawn(move || {
                let c = db::open_at(&path).unwrap();
                for i in 0..150 {
                    let claim = cl(
                        &format!("svc{}", i % 10),
                        "version",
                        &format!("{}.{}", t, i),
                        "prod",
                        &format!("2026-01-01T00:{:02}:{:02}Z", t, i % 60),
                        &format!("agent{t}"),
                        0.8,
                    );
                    engine::remember(&c, &claim, &format!("agent-{t}"), "mcp")
                        .expect("no SQLITE_BUSY under concurrency");
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let c = db::open_at(&path).unwrap();
    let events: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM events WHERE action='remember'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(events, 900, "every write is accounted for");
    let dup: i64 = c
        .query_row("SELECT COUNT(*) FROM (SELECT subject FROM facts WHERE status='current' GROUP BY subject, attribute, context HAVING COUNT(*) > 1)", [], |r| r.get(0))
        .unwrap();
    assert_eq!(dup, 0, "still one current value per slot");
    assert_eq!(db::agents(&c).unwrap().len(), 6);
}

#[test]
fn write_cost_does_not_grow_with_memory_size() {
    let c = mem();
    for i in 0..8000 {
        put(
            &c,
            cl(
                &format!("e{}", i % 800),
                &format!("a{}", i % 7),
                &format!("v{i}"),
                "global",
                "2026-01-01",
                "bulk",
                0.8,
            ),
        );
    }
    let t = std::time::Instant::now();
    for i in 0..200 {
        put(
            &c,
            cl(
                "fresh",
                &format!("x{i}"),
                "1",
                "global",
                "2026-01-01",
                "bulk",
                0.8,
            ),
        );
    }
    let per = t.elapsed().as_secs_f64() / 200.0;
    assert!(
        per < 0.02,
        "slot-local writes stay fast with 8k facts stored ({:.2} ms each)",
        per * 1e3
    );
}

// ---------------------------------------------------------------- reviewer

#[test]
fn reviewer_accepts_rejects_and_reverifies() {
    let c = mem();
    put(
        &c,
        cl(
            "db",
            "engine",
            "postgres",
            "prod",
            "2026-01-01",
            "dba",
            0.95,
        ),
    );
    let q = put(
        &c,
        cl("db", "engine", "mysql", "prod", "2026-02-01", "intern", 0.2),
    );
    assert_eq!(q.verdict, Verdict::Quarantine);
    let before = db::source_trust(&c, "intern", None).unwrap();
    engine::review(&c, q.fact_id, false, "alice").unwrap();
    assert_eq!(get(&c, q.fact_id).status, "rejected");
    assert!(db::source_trust(&c, "intern", None).unwrap() < before);
    assert!(
        engine::review(&c, q.fact_id, true, "alice").is_err(),
        "a decided claim cannot be re-reviewed"
    );

    let q2 = put(
        &c,
        cl(
            "db",
            "engine",
            "cockroach",
            "prod",
            "2026-03-01",
            "intern",
            0.2,
        ),
    );
    let o = engine::review(&c, q2.fact_id, true, "alice").unwrap();
    assert_eq!(o.verdict, Verdict::Replace);
    assert_eq!(get(&c, q2.fact_id).status, "merged");
    let cur = lineage(&c, "db", "engine", "prod")
        .into_iter()
        .find(|f| f.status == "current")
        .unwrap();
    assert_eq!(cur.value, "cockroach");
    assert_eq!(cur.agent, "alice", "the reviewer is recorded as the author");

    // stale -> re-verified by the reviewer
    let dep = put(
        &c,
        Claim {
            depends_on: vec!["db.engine@prod".into()],
            ..cl("app", "driver", "pg-1.0", "prod", "2026-03-02", "dev", 0.9)
        },
    );
    put(
        &c,
        cl(
            "db",
            "engine",
            "postgres",
            "prod",
            "2026-04-01",
            "dba",
            0.95,
        ),
    );
    assert_eq!(get(&c, dep.fact_id).status, "stale");
    engine::review(&c, dep.fact_id, true, "alice").unwrap();
    assert_eq!(get(&c, dep.fact_id).status, "current");
    assert!(engine::review(&c, 999_999, true, "alice").is_err());
}

#[test]
fn preview_is_a_true_dry_run() {
    let c = mem();
    put(&c, cl("p", "a", "1", "prod", "2026-01-01", "s", 0.9));
    let count = |sql: &str| -> i64 { c.query_row(sql, [], |r| r.get(0)).unwrap() };
    let snap = || {
        (
            count("SELECT COUNT(*) FROM facts"),
            count("SELECT COUNT(*) FROM events"),
            count("SELECT COUNT(*) FROM agents"),
            count("SELECT COUNT(*) FROM sources"),
            count("SELECT COUNT(*) FROM facts WHERE status='current'"),
        )
    };
    let before = snap();
    let o = engine::preview(
        &c,
        &cl("p", "a", "2", "prod", "2026-02-01", "brand-new-source", 0.9),
        "preview-agent",
        "http",
    )
    .unwrap();
    assert_eq!(o.verdict, Verdict::Replace);
    assert_eq!(snap(), before, "nothing was written");
}

#[test]
fn blocked_agents_are_refused_everywhere() {
    let c = mem();
    let mut s = Session::new(Some("rogue".into()));
    let (err, _) = tool(
        &c,
        &mut s,
        "remember",
        json!({"subject":"k","attribute":"v","value":"1"}),
    );
    assert!(!err);
    db::set_agent_blocked(&c, "rogue", true).unwrap();
    for (name, args) in [
        (
            "remember",
            json!({"subject":"k","attribute":"v","value":"2"}),
        ),
        ("recall", json!({"subject":"k","attribute":"v"})),
        ("search", json!({"query":"k"})),
        ("conflicts", json!({})),
    ] {
        let (err, t) = tool(&c, &mut s, name, args);
        assert!(err && t.contains("blocked"), "{name}: {t}");
    }
    assert!(
        engine::remember(
            &c,
            &cl("k", "v", "3", "global", "2026-01-01", "x", 0.9),
            "rogue",
            "cli"
        )
        .is_err(),
        "blocked on every channel"
    );
    let denied: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM events WHERE agent='rogue' AND action='denied'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(denied, 5);
    db::set_agent_blocked(&c, "rogue", false).unwrap();
    assert!(!tool(&c, &mut s, "recall", json!({"subject":"k","attribute":"v"})).0);
}

// ---------------------------------------------------------------- upgrade

#[test]
fn databases_from_older_versions_are_migrated() {
    let dir = std::env::temp_dir().join(format!("mm-pov-mig-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("old.db");
    let _ = std::fs::remove_file(&path);
    {
        let old = rusqlite::Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE agents(name TEXT NOT NULL, channel TEXT NOT NULL, first_seen TEXT NOT NULL, last_seen TEXT NOT NULL, ops INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(name, channel));
             INSERT INTO agents VALUES('legacy','cli','2026-01-01T00:00:00Z','2026-01-01T00:00:00Z',3);",
        )
        .unwrap();
    }
    std::env::set_var("MEMORYMESH_PRIVACY", "off");
    let c = db::open_at(&path).unwrap();
    let a = db::agents(&c).unwrap();
    assert_eq!(a.len(), 1);
    assert!(!a[0].blocked, "new column added with a safe default");
    db::open_at(&path).unwrap();
    put(&c, cl("m", "a", "1", "global", "2026-01-01", "s", 0.9));
}
