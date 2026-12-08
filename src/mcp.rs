//! MCP server (JSON-RPC 2.0 over stdio) so any agent — Claude Code, Claude Desktop,
//! Cursor, Codex … — can use MemoryMesh as its long-term memory.
//! The calling agent's LLM extracts structured claims; MemoryMesh does the reasoning.

use crate::db::{self, Res};
use crate::engine::{self, Claim};
use crate::query;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn tools() -> Value {
    json!([
      {
        "name": "remember",
        "description": "Store a fact in conflict-aware memory. Extract ONE atomic fact: subject (entity), attribute, value. MemoryMesh decides NEW / DUPLICATE / MODIFY / REPLACE / COEXIST / BACKFILL / QUARANTINE, keeps history, tracks provenance & trust, and cascades staleness to dependent facts.",
        "inputSchema": {
          "type": "object",
          "properties": {
            "subject": {"type": "string", "description": "entity, e.g. 'server_a' or 'user_ravi'"},
            "attribute": {"type": "string", "description": "property, e.g. 'python_version', 'city'"},
            "value": {"type": "string"},
            "context": {"type": "string", "description": "scope where the fact holds, e.g. 'prod', 'staging', 'weekends' (default 'global')"},
            "valid_from": {"type": "string", "description": "when it became true (YYYY-MM-DD or RFC3339); default now"},
            "source": {"type": "string", "description": "where the info came from, e.g. 'ops-team', 'user', 'slack'"},
            "trust": {"type": "number", "description": "initial trust of a NEW source 0..1 (learned afterwards)"},
            "depends_on": {"type": "array", "items": {"type": "string"}, "description": "slots this fact relies on: 'subject.attribute@context'"},
            "multi": {"type": "boolean", "description": "attribute may hold many values at once"},
            "half_life_days": {"type": "number", "description": "volatility: confidence half-life for this attribute"}
          },
          "required": ["subject", "attribute", "value"]
        }
      },
      {
        "name": "recall",
        "description": "Get what is believed about subject.attribute (optionally in a context and/or as of a past date), with confidence, provenance, history and warnings (stale / quarantined / decayed).",
        "inputSchema": {
          "type": "object",
          "properties": {
            "subject": {"type": "string"}, "attribute": {"type": "string"},
            "context": {"type": "string"}, "as_of": {"type": "string", "description": "YYYY-MM-DD for time travel"}
          },
          "required": ["subject", "attribute"]
        }
      },
      {
        "name": "search",
        "description": "Find current memories whose subject/attribute/value/context contains the text.",
        "inputSchema": {"type": "object", "properties": {"query": {"type": "string"}}, "required": ["query"]}
      },
      {
        "name": "why",
        "description": "Explain a fact: provenance, verdict reasoning, lineage over time, dependencies and audit events.",
        "inputSchema": {"type": "object", "properties": {"fact_id": {"type": "integer"}}, "required": ["fact_id"]}
      },
      {
        "name": "conflicts",
        "description": "List open problems: quarantined (unverified) claims and stale facts needing re-verification.",
        "inputSchema": {"type": "object", "properties": {}}
      }
    ])
}

fn text(s: String) -> Value {
    json!({"content": [{"type": "text", "text": s}]})
}

/// Run a tool for `agent`. Blocked agents are refused, and every result is passed
/// through the privacy [`Redactor`](crate::privacy::Redactor) before it leaves for the
/// (cloud) agent, so no raw PII escapes through values, reasons, notes or lineage.
fn call(conn: &rusqlite::Connection, agent: &str, name: &str, args: &Value) -> Res<Value> {
    db::guard(conn, agent, "mcp", name)?;
    let mut v = call_tool(conn, agent, name, args)?;
    crate::privacy::Redactor::load(conn)?.value(&mut v);
    Ok(v)
}

fn call_tool(conn: &rusqlite::Connection, agent: &str, name: &str, args: &Value) -> Res<Value> {
    let gs = |k: &str| args.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
    match name {
        "remember" => {
            let claim: Claim = serde_json::from_value(args.clone())?;
            let o = engine::remember(conn, &claim, agent, "mcp")?;
            let f = db::fact(conn, o.fact_id)?;
            let shown = f
                .as_ref()
                .map(|f| f.shared_value().to_string())
                .unwrap_or(o.value.clone());
            let mut s = format!(
                "{} #{} {} = '{}'\nreason: {}",
                o.verdict.as_str(),
                o.fact_id,
                o.slot,
                shown,
                o.reason
            );
            if let Some(x) = o.superseded {
                s.push_str(&format!("\nsuperseded #{x} (kept as history)"));
            }
            if !o.cascaded_stale.is_empty() {
                s.push_str(&format!(
                    "\ncascade: facts {:?} are now STALE",
                    o.cascaded_stale
                ));
            }
            if !o.rejected.is_empty() {
                s.push_str(&format!("\nrejected quarantined claims {:?}", o.rejected));
            }
            if let Some(p) = f.and_then(|f| f.pii) {
                s.push_str(&format!(
                    "\nprivacy: PII ({p}) shielded by parda; raw value stays local"
                ));
            }
            Ok(text(s))
        }
        "recall" => {
            let r = query::recall(
                conn,
                &gs("subject").unwrap_or_default(),
                &gs("attribute").unwrap_or_default(),
                gs("context").as_deref(),
                gs("as_of").as_deref(),
            )?;
            db::log_event(
                conn,
                agent,
                "mcp",
                "recall",
                &args.to_string(),
                None,
                r.answers.first().map(|a| a.fact.id),
                None,
            )?;
            Ok(text(query::render_recall(&r, true)))
        }
        "search" => {
            let fs = query::search(conn, &gs("query").unwrap_or_default())?;
            let mut s = String::new();
            for f in fs {
                s.push_str(&format!(
                    "#{} {} = '{}' [{}] conf {:.2}\n",
                    f.id,
                    f.slot(),
                    f.shared_value(),
                    f.status,
                    f.confidence
                ));
            }
            Ok(text(if s.is_empty() { "no matches".into() } else { s }))
        }
        "why" => {
            let id = args
                .get("fact_id")
                .and_then(|v| v.as_i64())
                .ok_or("fact_id required")?;
            let mut v = query::why(conn, id)?;
            if v["fact"]["redacted"].is_string() {
                v["fact"]["value"] = v["fact"]["redacted"].clone();
            }
            Ok(text(query::render_why(&v)))
        }
        "conflicts" => {
            let fs = db::facts_where(conn, "status IN ('quarantined','stale') ORDER BY id", &[])?;
            let mut s = String::new();
            for f in fs {
                s.push_str(&format!(
                    "#{} {} = '{}' [{}] source '{}' — {}\n",
                    f.id,
                    f.slot(),
                    f.shared_value(),
                    f.status,
                    f.source,
                    f.note.clone().unwrap_or(f.reason.clone())
                ));
            }
            Ok(text(if s.is_empty() {
                "no open conflicts".into()
            } else {
                s
            }))
        }
        _ => Err(format!("unknown tool {name}").into()),
    }
}

/// Per-connection MCP state.
pub struct Session {
    /// Agent name used for provenance (from `--agent` or the client's `clientInfo.name`).
    pub agent: String,
    /// When true, `clientInfo.name` from `initialize` does not override `agent`.
    pub fixed: bool,
}

impl Session {
    /// New session; `agent_override` pins the agent name (e.g. `--agent claude-code`).
    pub fn new(agent_override: Option<String>) -> Self {
        match agent_override {
            Some(a) => Session {
                agent: a,
                fixed: true,
            },
            None => Session {
                agent: "mcp-agent".into(),
                fixed: false,
            },
        }
    }
}

/// Handle one JSON-RPC message. Returns the response, or `None` for notifications.
pub fn handle(conn: &rusqlite::Connection, session: &mut Session, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let result: Result<Value, String> = match method {
        "initialize" => {
            if !session.fixed {
                if let Some(n) = params.pointer("/clientInfo/name").and_then(|v| v.as_str()) {
                    session.agent = n.to_string();
                }
            }
            let _ = db::touch_agent(conn, &session.agent, "mcp");
            let _ = db::log_event(
                conn,
                &session.agent,
                "mcp",
                "connect",
                &params.to_string(),
                None,
                None,
                Some("agent connected via MCP"),
            );
            let pv = params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or("2025-06-18");
            Ok(json!({
                "protocolVersion": pv,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "memorymesh", "version": env!("CARGO_PKG_VERSION")},
                "instructions": "MemoryMesh is the default long-term memory on this machine, shared by every agent the user runs. Conflict-aware: use `remember` for every durable fact you learn (one atomic subject/attribute/value each, with context, source and valid_from when known). Use `recall` before answering questions about remembered entities; respect warnings about stale or quarantined information."
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": tools()})),
        "tools/call" => {
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match call(conn, &session.agent, name, &args) {
                Ok(v) => v,
                Err(e) => {
                    json!({"content":[{"type":"text","text": format!("error: {e}")}], "isError": true})
                }
            })
        }
        m if m.starts_with("notifications/") => return None,
        _ => Err(format!("method not found: {method}")),
    };
    let id = id?;
    Some(match result {
        Ok(r) => json!({"jsonrpc":"2.0","id":id,"result":r}),
        Err(e) => json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":e}}),
    })
}

/// Run the MCP server on stdin/stdout until EOF. Logs go to stderr only.
pub fn serve(agent_override: Option<String>) -> Res<()> {
    let conn = db::open()?;
    let mut session = Session::new(agent_override);
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    eprintln!(
        "memorymesh MCP server on stdio · db {}",
        db::db_path().display()
    );
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<Value>(&line) {
            // JSON-RPC batch (older MCP clients): answer every request in one array.
            Ok(Value::Array(batch)) => {
                let out: Vec<Value> = batch
                    .iter()
                    .filter_map(|m| handle(&conn, &mut session, m))
                    .collect();
                (!out.is_empty()).then_some(Value::Array(out))
            }
            Ok(msg) => handle(&conn, &mut session, &msg),
            Err(e) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":e.to_string()}}),
            ),
        };
        if let Some(r) = resp {
            writeln!(out, "{r}")?;
            out.flush()?;
        }
    }
    Ok(())
}
