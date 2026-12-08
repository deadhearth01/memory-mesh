//! Local web console (127.0.0.1 only): memory graph, time travel, audit timeline,
//! connected agents, learned source trust, plus a small REST API for agents.

use crate::db::{self, Res};
use crate::engine::{self, Claim};
use crate::query;
use serde_json::{json, Value};
use tiny_http::{Header, Method, Response, Server};

const INDEX: &str = include_str!("../web/index.html");

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 2;
                } else {
                    out.push(b'%');
                }
            }
            x => out.push(x),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn qs(url: &str, key: &str) -> Option<String> {
    let q = url.split_once('?')?.1;
    q.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (k == key).then(|| decode(v)).filter(|v| !v.is_empty())
    })
}

fn json_resp(v: &Value, code: u16) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(v.to_string())
        .with_status_code(code)
        .with_header(Header::from_bytes("Content-Type", "application/json").unwrap())
}

/// Serve the console and REST API on `127.0.0.1:port` (blocking).
pub fn serve(port: u16, open: bool) -> Res<()> {
    let addr = format!("127.0.0.1:{port}");
    let server = Server::http(&addr).map_err(|e| format!("cannot bind {addr}: {e}"))?;
    let url = format!("http://{addr}");
    println!("MemoryMesh console  {url}\n  db       {}\n  privacy  {}\n  API      GET /api/state · GET /api/recall?subject=&attribute=&context=&as_of= · GET /api/why?id= · POST /api/remember\n  (Ctrl+C to stop)", db::db_path().display(), crate::privacy::status());
    if open {
        let cmd = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        let _ = std::process::Command::new(cmd).arg(&url).spawn();
    }
    for mut req in server.incoming_requests() {
        let url = req.url().to_string();
        let path = url.split('?').next().unwrap_or("/").to_string();
        let agent = req
            .headers()
            .iter()
            .find(|h| h.field.equiv("X-Agent"))
            .map(|h| h.value.as_str().to_string())
            .unwrap_or_else(|| "web-console".into());
        let res: Result<Response<std::io::Cursor<Vec<u8>>>, Box<dyn std::error::Error>> = (|| {
            let conn = db::open()?;
            Ok(match (req.method(), path.as_str()) {
                (Method::Get, "/") | (Method::Get, "/index.html") => Response::from_string(INDEX)
                    .with_header(
                        Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap(),
                    ),
                (Method::Get, "/api/state") => json_resp(&query::state(&conn)?, 200),
                (Method::Get, "/api/stats") => json_resp(&query::stats(&conn)?, 200),
                (Method::Get, "/api/why") => {
                    let id: i64 = qs(&url, "id")
                        .and_then(|s| s.parse().ok())
                        .ok_or("id required")?;
                    let v = query::why(&conn, id)?;
                    json_resp(&json!({"data": v, "text": query::render_why(&v)}), 200)
                }
                (Method::Get, "/api/recall") => {
                    let r = query::recall(
                        &conn,
                        &qs(&url, "subject").unwrap_or_default(),
                        &qs(&url, "attribute").unwrap_or_default(),
                        qs(&url, "context").as_deref(),
                        qs(&url, "as_of").as_deref(),
                    )?;
                    db::touch_agent(&conn, &agent, "http")?;
                    db::log_event(
                        &conn,
                        &agent,
                        "http",
                        "recall",
                        &url,
                        None,
                        r.answers.first().map(|a| a.fact.id),
                        None,
                    )?;
                    let redact = agent != "web-console";
                    json_resp(
                        &json!({"data": r, "text": query::render_recall(&r, redact)}),
                        200,
                    )
                }
                (Method::Post, "/api/remember") => {
                    let mut body = String::new();
                    req.as_reader().read_to_string(&mut body)?;
                    let claim: Claim = serde_json::from_str(&body)?;
                    let o = engine::remember(&conn, &claim, &agent, "http")?;
                    json_resp(&serde_json::to_value(&o)?, 200)
                }
                _ => json_resp(&json!({"error": "not found"}), 404),
            })
        })(
        );
        let resp = match res {
            Ok(r) => r,
            Err(e) => json_resp(&json!({"error": e.to_string()}), 400),
        };
        let _ = req.respond(resp);
    }
    Ok(())
}
