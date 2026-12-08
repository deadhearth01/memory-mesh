//! MCP (JSON-RPC 2.0) protocol behaviour, exercised through `mcp::handle`.

mod common;
use common::*;
use memorymesh::{db, mcp};
use serde_json::{json, Value};

fn call(c: &rusqlite::Connection, s: &mut mcp::Session, id: i64, name: &str, args: Value) -> Value {
    mcp::handle(c, s, &json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap()
}

fn text(v: &Value) -> String {
    v["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn full_mcp_session() {
    let c = mem();
    let mut s = mcp::Session::new(None);
    let init = mcp::handle(
        &c,
        &mut s,
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","clientInfo":{"name":"claude-code","version":"1"},"capabilities":{}}}),
    )
    .unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "memorymesh");
    assert_eq!(
        s.agent, "claude-code",
        "agent identity taken from clientInfo"
    );
    assert!(mcp::handle(
        &c,
        &mut s,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"})
    )
    .is_none());

    let tools = mcp::handle(
        &c,
        &mut s,
        &json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}),
    )
    .unwrap();
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["remember", "recall", "search", "why", "conflicts"]);
    for t in tools["result"]["tools"].as_array().unwrap() {
        assert_eq!(t["inputSchema"]["type"], "object");
    }

    let r = call(
        &c,
        &mut s,
        3,
        "remember",
        json!({"subject":"Server A","attribute":"python_version","value":"3.10","context":"prod","source":"ops","trust":0.9,"valid_from":"2026-01-10"}),
    );
    assert!(text(&r).starts_with("NEW #1"));
    let r = call(
        &c,
        &mut s,
        4,
        "remember",
        json!({"subject":"lib_x","attribute":"ok","value":"yes","context":"prod","depends_on":["server_a.python_version@prod"],"valid_from":"2026-01-11"}),
    );
    assert!(text(&r).starts_with("NEW"));
    let r = call(
        &c,
        &mut s,
        5,
        "remember",
        json!({"subject":"server_a","attribute":"python_version","value":"3.12","context":"prod","source":"ops","valid_from":"2026-03-04"}),
    );
    let t = text(&r);
    assert!(
        t.starts_with("REPLACE") && t.contains("superseded #1") && t.contains("STALE"),
        "{t}"
    );
    let r = call(
        &c,
        &mut s,
        6,
        "remember",
        json!({"subject":"server_a","attribute":"python_version","value":"2.7","context":"prod","source":"rumor","trust":0.1}),
    );
    assert!(text(&r).starts_with("QUARANTINE"));

    let t = text(&call(
        &c,
        &mut s,
        7,
        "recall",
        json!({"subject":"server_a","attribute":"python_version","context":"prod"}),
    ));
    assert!(t.contains("=> 3.12") && t.contains("quarantined"), "{t}");
    let t = text(&call(
        &c,
        &mut s,
        8,
        "recall",
        json!({"subject":"server_a","attribute":"python_version","context":"prod","as_of":"2026-02-01"}),
    ));
    assert!(t.contains("=> 3.10"), "{t}");
    assert!(
        text(&call(&c, &mut s, 9, "search", json!({"query":"lib_x"}))).contains("lib_x.ok@prod")
    );
    assert!(text(&call(&c, &mut s, 10, "why", json!({"fact_id":1}))).contains("lineage"));
    let t = text(&call(&c, &mut s, 11, "conflicts", json!({})));
    assert!(t.contains("quarantined") && t.contains("stale"), "{t}");

    // errors are reported in-band, not as crashes
    let e = call(&c, &mut s, 12, "remember", json!({"subject":"x"}));
    assert_eq!(e["result"]["isError"], true);
    let e = call(&c, &mut s, 13, "nope", json!({}));
    assert_eq!(e["result"]["isError"], true);
    let e = mcp::handle(
        &c,
        &mut s,
        &json!({"jsonrpc":"2.0","id":14,"method":"resources/list"}),
    )
    .unwrap();
    assert_eq!(e["error"]["code"], -32601);
    assert_eq!(
        mcp::handle(
            &c,
            &mut s,
            &json!({"jsonrpc":"2.0","id":15,"method":"ping"})
        )
        .unwrap()["result"],
        json!({})
    );

    // provenance: everything was written by the MCP client
    let agents = db::agents(&c).unwrap();
    assert!(agents
        .iter()
        .any(|a| a.name == "claude-code" && a.channel == "mcp" && a.ops >= 5));
    assert!(db::fact(&c, 1).unwrap().unwrap().agent == "claude-code");
}

#[test]
fn pinned_agent_name_wins_over_client_info() {
    let c = mem();
    let mut s = mcp::Session::new(Some("cursor".into()));
    mcp::handle(
        &c,
        &mut s,
        &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"something-else"}}}),
    );
    assert_eq!(s.agent, "cursor");
}
