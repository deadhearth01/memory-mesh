//! The local web console and REST API, over real HTTP: features, security model and privacy.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

struct Srv {
    port: u16,
    token: String,
    db: std::path::PathBuf,
}

/// One server for the whole file (the DB path is process-global configuration).
fn srv() -> &'static Srv {
    static S: OnceLock<Srv> = OnceLock::new();
    S.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("memorymesh-web-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("mesh.db");
        for ext in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{ext}", db.display()));
        }
        std::env::set_var("MEMORYMESH_DB", &db);
        std::env::set_var("MEMORYMESH_PRIVACY", "off");
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::thread::spawn(move || memorymesh::web::serve(port, false).unwrap());
        for _ in 0..100 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        let (_, html) = raw(
            port,
            "GET",
            "/",
            &[("Host", &format!("127.0.0.1:{port}"))],
            "",
        );
        let token = html
            .split("name=\"mm-token\" content=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .unwrap()
            .to_string();
        assert_eq!(token.len(), 32, "console token is 128-bit hex");
        Srv { port, token, db }
    })
}

fn raw(port: u16, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    req.push_str(body);
    s.write_all(req.as_bytes()).unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).unwrap();
    let code: u16 = buf[9..12].parse().unwrap();
    let body = buf
        .split_once("\r\n\r\n")
        .map(|x| x.1.to_string())
        .unwrap_or_default();
    (code, body)
}

/// A well-behaved local client (correct Host, JSON content type), optionally the console.
fn http(
    method: &str,
    path: &str,
    extra: &[(&str, &str)],
    body: &str,
    console: bool,
) -> (u16, Value) {
    let s = srv();
    let host = format!("127.0.0.1:{}", s.port);
    let mut h: Vec<(&str, &str)> = vec![("Host", &host)];
    if method == "POST" {
        h.push(("Content-Type", "application/json"));
    }
    if console {
        h.push(("X-MM-Token", &s.token));
    }
    h.extend_from_slice(extra);
    let (code, b) = raw(s.port, method, path, &h, body);
    (code, serde_json::from_str(&b).unwrap_or(Value::String(b)))
}

fn claim(s: &str, v: &str, at: &str, src: &str, trust: f64) -> String {
    json!({"subject":s,"attribute":"py","value":v,"context":"prod","source":src,"trust":trust,"valid_from":at}).to_string()
}

#[test]
fn console_and_rest_api() {
    let (code, html) = http("GET", "/", &[], "", false);
    assert_eq!(code, 200);
    let html = html.as_str().unwrap().to_string();
    assert!(html.contains("MemoryMesh") && html.contains("/vendor/vis-network.min.js"));
    assert!(!html.contains("__MM_TOKEN__"), "token is injected");
    let (code, js) = http("GET", "/vendor/vis-network.min.js", &[], "", false);
    assert_eq!(code, 200);
    assert!(
        js.as_str().unwrap().contains("vis-network"),
        "graph library served offline"
    );

    let (code, o) = http(
        "POST",
        "/api/remember",
        &[("X-Agent", "web-agent")],
        &claim("srv", "3.10", "2026-01-01", "ops", 0.9),
        false,
    );
    assert_eq!(code, 200, "{o}");
    assert_eq!(o["verdict"], "NEW");
    let (_, o) = http(
        "POST",
        "/api/remember",
        &[("X-Agent", "web-agent")],
        &claim("srv", "3.12", "2026-03-01", "ops", 0.9),
        false,
    );
    assert_eq!(o["verdict"], "REPLACE");

    let (code, j) = http(
        "GET",
        "/api/recall?subject=srv&attribute=py&context=prod&as_of=2026-02-01",
        &[],
        "",
        false,
    );
    assert_eq!(code, 200);
    assert_eq!(j["data"]["answers"][0]["fact"]["value"], "3.10");

    let (_, st) = http("GET", "/api/state", &[], "", true);
    assert_eq!(st["console"], true);
    let facts: Vec<&Value> = st["facts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["subject"] == "srv")
        .collect();
    assert_eq!(facts.len(), 2, "every memory is stored");
    assert!(st["agents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["name"] == "web-agent" && a["channel"] == "http"));

    let id = facts[0]["id"].as_i64().unwrap();
    let (code, w) = http("GET", &format!("/api/why?id={id}"), &[], "", false);
    assert_eq!(code, 200);
    assert!(w["data"]["lineage"].is_array());

    // dry-run preview changes nothing (other tests share this server, so check the slot itself)
    let (code, p) = http(
        "POST",
        "/api/preview",
        &[],
        &claim("srv", "3.13", "2026-04-01", "ops", 0.9),
        false,
    );
    assert_eq!(code, 200);
    assert_eq!(p["verdict"], "REPLACE");
    let (_, after) = http("GET", "/api/state", &[], "", true);
    let t = after.to_string();
    assert!(
        !t.contains("3.13"),
        "preview stored nothing: no fact, no audit event"
    );
    let cur: Vec<&Value> = after["facts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["subject"] == "srv" && f["status"] == "current")
        .collect();
    assert_eq!(cur.len(), 1);
    assert_eq!(cur[0]["value"], "3.12");

    assert_eq!(
        http("POST", "/api/remember", &[], "{not json", false).0,
        400
    );
    assert_eq!(
        http("POST", "/api/remember", &[], r#"{"subject":"x"}"#, false).0,
        400
    );
    assert_eq!(http("GET", "/api/why?id=999999", &[], "", false).0, 400);
    assert_eq!(http("GET", "/nope", &[], "", false).0, 404);
}

#[test]
fn security_model() {
    let s = srv();
    let body = claim("sec", "1", "2026-01-01", "x", 0.9);
    // DNS rebinding: a foreign Host header is refused
    let (code, _) = raw(
        s.port,
        "GET",
        "/api/state",
        &[("Host", "evil.example:7777")],
        "",
    );
    assert_eq!(code, 403);
    let (code, _) = raw(
        s.port,
        "GET",
        "/",
        &[("Host", &format!("attacker.test:{}", s.port))],
        "",
    );
    assert_eq!(code, 403);
    // CSRF: cross-origin POST refused, even with a JSON content type
    let (code, _) = http(
        "POST",
        "/api/remember",
        &[("Origin", "http://evil.example")],
        &body,
        false,
    );
    assert_eq!(code, 403);
    // simple (form/text) POSTs cannot be sent without a CORS preflight
    let host = format!("127.0.0.1:{}", s.port);
    let (code, _) = raw(
        s.port,
        "POST",
        "/api/remember",
        &[("Host", &host), ("Content-Type", "text/plain")],
        &body,
    );
    assert_eq!(code, 415);
    // same-origin console POST works
    let origin = format!("http://127.0.0.1:{}", s.port);
    let (code, _) = http("POST", "/api/remember", &[("Origin", &origin)], &body, true);
    assert_eq!(code, 200);
    // admin endpoints need the console token
    for (p, b) in [
        ("/api/review", r#"{"id":1,"accept":true}"#),
        ("/api/agents/block", r#"{"name":"x","blocked":true}"#),
        ("/api/privacy/scan", r#"{"text":"a@b.com"}"#),
        ("/api/integrations/connect", "{}"),
    ] {
        assert_eq!(
            http("POST", p, &[], b, false).0,
            403,
            "{p} must require the console"
        );
    }
    assert_eq!(http("GET", "/api/integrations", &[], "", false).0, 403);
    let (code, _) = http(
        "POST",
        "/api/review",
        &[],
        r#"{"id":1,"accept":true}"#,
        true,
    );
    assert_ne!(code, 403, "console may review");
    // oversized bodies are refused
    let big = format!(
        r#"{{"subject":"s","attribute":"a","value":"{}"}}"#,
        "x".repeat(1_100_000)
    );
    assert_eq!(http("POST", "/api/remember", &[], &big, false).0, 400);
}

#[test]
fn privacy_redaction_for_non_console_clients() {
    let s = srv();
    let (_, o) = http("POST", "/api/remember", &[("X-Agent", "hr")], &json!({"subject":"ravi","attribute":"email","value":"ravi.k@example.com","source":"hr","trust":0.9,"valid_from":"2026-01-01"}).to_string(), false);
    let id = o["fact_id"].as_i64().unwrap();
    let (_, o2) = http("POST", "/api/remember", &[("X-Agent", "hr")], &json!({"subject":"ravi","attribute":"email","value":"ravi.new@example.com","source":"hr","trust":0.9,"valid_from":"2026-02-01"}).to_string(), false);
    let id2 = o2["fact_id"].as_i64().unwrap();
    // Simulate what Parda records at ingest (Parda itself is optional in CI).
    let c = memorymesh::db::open_at(&s.db).unwrap();
    c.execute(
        "UPDATE facts SET pii='EMAIL', redacted='[EMAIL_1]' WHERE id=?1",
        [id],
    )
    .unwrap();
    c.execute(
        "UPDATE facts SET pii='EMAIL', redacted='[EMAIL_2]' WHERE id=?1",
        [id2],
    )
    .unwrap();

    for path in [
        "/api/state".to_string(),
        format!("/api/why?id={id2}"),
        "/api/recall?subject=ravi&attribute=email".to_string(),
        "/api/stats".to_string(),
    ] {
        let (code, v) = http("GET", &path, &[("X-Agent", "cloud-agent")], "", false);
        assert_eq!(code, 200, "{path}");
        let t = v.to_string();
        assert!(
            !t.contains("ravi.k@example.com") && !t.contains("ravi.new@example.com"),
            "raw PII leaked via {path}: {t}"
        );
    }
    let (_, why) = http("GET", &format!("/api/why?id={id2}"), &[], "", false);
    assert!(
        why.to_string().contains("[EMAIL_1]"),
        "reason/lineage are scrubbed, not dropped"
    );
    // a client cannot claim to be the console by name
    let (_, v) = http(
        "GET",
        "/api/state",
        &[("X-Agent", "web-console")],
        "",
        false,
    );
    assert!(!v.to_string().contains("ravi.k@example.com"));
    // the console (token) sees raw values
    let (_, v) = http("GET", "/api/state", &[], "", true);
    assert!(v.to_string().contains("ravi.k@example.com"));
}

#[test]
fn console_manages_agents_and_conflicts() {
    // a trusted fact, then a low-trust contradiction from another agent
    let (_, a) = http("POST", "/api/remember", &[("X-Agent", "ops")], &json!({"subject":"box","attribute":"os","value":"ubuntu","source":"ops","trust":0.95,"valid_from":"2026-01-01"}).to_string(), false);
    assert_eq!(a["verdict"], "NEW");
    let (_, q) = http("POST", "/api/remember", &[("X-Agent", "gossip")], &json!({"subject":"box","attribute":"os","value":"windows","source":"gossip","trust":0.2,"valid_from":"2026-02-01"}).to_string(), false);
    assert_eq!(q["verdict"], "QUARANTINE");
    let qid = q["fact_id"].as_i64().unwrap();

    // reject from the console: claim rejected, source penalised
    let (code, r) = http(
        "POST",
        "/api/review",
        &[],
        &json!({"id": qid, "accept": false}).to_string(),
        true,
    );
    assert_eq!(code, 200, "{r}");
    let (_, st) = http("GET", "/api/state", &[], "", true);
    let f = st["facts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == qid)
        .unwrap()
        .clone();
    assert_eq!(f["status"], "rejected");
    let g = st["sources"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "gossip")
        .unwrap()
        .clone();
    assert!(g["trust"].as_f64().unwrap() < 0.2);
    // reviewing twice is an error, not a crash
    assert_eq!(
        http(
            "POST",
            "/api/review",
            &[],
            &json!({"id": qid, "accept": true}).to_string(),
            true
        )
        .0,
        400
    );

    // a new held claim, accepted by the human reviewer -> becomes the belief
    let (_, q2) = http("POST", "/api/remember", &[("X-Agent", "gossip")], &json!({"subject":"box","attribute":"os","value":"debian","source":"gossip","trust":0.1,"valid_from":"2026-03-01"}).to_string(), false);
    assert_eq!(q2["verdict"], "QUARANTINE");
    let (code, acc) = http(
        "POST",
        "/api/review",
        &[],
        &json!({"id": q2["fact_id"], "accept": true}).to_string(),
        true,
    );
    assert_eq!(code, 200, "{acc}");
    let (_, rc) = http("GET", "/api/recall?subject=box&attribute=os", &[], "", true);
    assert_eq!(rc["data"]["answers"][0]["fact"]["value"], "debian");

    // block an agent: its writes and reads are refused and audited; unblock restores it
    let (code, _) = http(
        "POST",
        "/api/agents/block",
        &[],
        r#"{"name":"gossip","blocked":true}"#,
        true,
    );
    assert_eq!(code, 200);
    let (code, e) = http(
        "POST",
        "/api/remember",
        &[("X-Agent", "gossip")],
        &json!({"subject":"box","attribute":"os","value":"bsd"}).to_string(),
        false,
    );
    assert_eq!(code, 403, "{e}");
    let (code, _) = http(
        "GET",
        "/api/recall?subject=box&attribute=os",
        &[("X-Agent", "gossip")],
        "",
        false,
    );
    assert_eq!(code, 403);
    let (_, st) = http("GET", "/api/state", &[], "", true);
    assert!(st["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["agent"] == "gossip" && e["action"] == "denied"));
    assert!(st["agents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["name"] == "gossip" && a["blocked"] == true));
    assert_eq!(
        http(
            "POST",
            "/api/agents/block",
            &[],
            r#"{"name":"web-console","blocked":true}"#,
            true
        )
        .0,
        400
    );
    assert_eq!(
        http(
            "POST",
            "/api/agents/block",
            &[],
            r#"{"name":"nobody","blocked":true}"#,
            true
        )
        .0,
        400
    );
    http(
        "POST",
        "/api/agents/block",
        &[],
        r#"{"name":"gossip","blocked":false}"#,
        true,
    );
    let (code, _) = http(
        "POST",
        "/api/remember",
        &[("X-Agent", "gossip")],
        &json!({"subject":"box2","attribute":"os","value":"bsd"}).to_string(),
        false,
    );
    assert_eq!(code, 200);

    let (code, i) = http("GET", "/api/integrations", &[], "", true);
    assert_eq!(code, 200);
    let names: Vec<&str> = i["integrations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    for n in [
        "Claude Code",
        "Claude Desktop",
        "Cursor",
        "Windsurf",
        "Gemini CLI",
        "Codex CLI",
    ] {
        assert!(names.contains(&n), "{n} missing");
    }
}
