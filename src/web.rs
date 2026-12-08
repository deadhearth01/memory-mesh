//! Local web console (127.0.0.1 only) and REST API.
//!
//! Security model:
//! * binds to loopback only;
//! * rejects any request whose `Host` is not `127.0.0.1:<port>` / `localhost:<port>`
//!   (defeats DNS rebinding);
//! * `POST` requires `Content-Type: application/json` and, when an `Origin` is sent,
//!   a same-origin one (defeats CSRF from other web pages);
//! * blocking an agent refuses every data route for that agent name. Over HTTP the name comes
//!   from the `X-Agent` header, so blocking stops a misbehaving agent, not a hostile local
//!   process; the per-run console token is the real boundary for console-only actions.
//! * the console page carries a random per-run token. Only requests bearing it see raw
//!   values and may use admin endpoints (review, block agents, connect integrations).
//!   Every other client gets Parda-redacted output, exactly like an MCP agent.

use crate::db::{self, Res};
use crate::engine::{self, Claim};
use crate::privacy::Redactor;
use crate::{query, setup};
use serde_json::{json, Value};
use std::io::Read;
use tiny_http::{Header, Method, Request, Response, Server};

const INDEX: &str = include_str!("../web/index.html");
const VIS: &str = include_str!("../web/vendor/vis-network.min.js");
const MAX_BODY: u64 = 1 << 20;
const CONSOLE_ONLY: &str = "this endpoint is only available to the local console";

type Resp = Response<std::io::Cursor<Vec<u8>>>;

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

fn header(req: &Request, name: &str) -> Option<String> {
    req.headers()
        .iter()
        .find(|h| h.field.as_str().as_str().eq_ignore_ascii_case(name))
        .map(|h| h.value.as_str().to_string())
}

fn hdr(k: &str, v: &str) -> Header {
    Header::from_bytes(k, v).expect("static header")
}

fn json_resp(v: &Value, code: u16) -> Resp {
    Response::from_string(v.to_string())
        .with_status_code(code)
        .with_header(hdr("Content-Type", "application/json"))
        .with_header(hdr("Cache-Control", "no-store"))
        .with_header(hdr("X-Content-Type-Options", "nosniff"))
}

fn err(msg: &str, code: u16) -> Resp {
    json_resp(&json!({ "error": msg }), code)
}

/// A random 128-bit hex token for this console run.
fn new_token() -> String {
    let mut buf = [0u8; 16];
    let os = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .is_ok();
    if !os {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        for (i, chunk) in buf.chunks_mut(8).enumerate() {
            let mut h = RandomState::new().build_hasher();
            h.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
            );
            h.write_u32(std::process::id());
            h.write_usize(i);
            chunk.copy_from_slice(&h.finish().to_le_bytes());
        }
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn body_json(req: &mut Request) -> Res<Value> {
    if req.body_length().unwrap_or(0) as u64 > MAX_BODY {
        return Err("body too large".into());
    }
    let mut body = String::new();
    req.as_reader().take(MAX_BODY).read_to_string(&mut body)?;
    Ok(serde_json::from_str(&body)?)
}

struct Ctx {
    port: u16,
    token: String,
}

impl Ctx {
    fn host_ok(&self, host: Option<&str>) -> bool {
        match host {
            None => true,
            Some(h) => {
                let h = h.trim().to_ascii_lowercase();
                h == format!("127.0.0.1:{}", self.port) || h == format!("localhost:{}", self.port)
            }
        }
    }

    fn origin_ok(&self, origin: Option<&str>) -> bool {
        match origin {
            None => true,
            Some(o) => {
                let o = o.trim().to_ascii_lowercase();
                o == format!("http://127.0.0.1:{}", self.port)
                    || o == format!("http://localhost:{}", self.port)
            }
        }
    }

    fn handle(&self, req: &mut Request) -> Resp {
        if !self.host_ok(header(req, "Host").as_deref()) {
            return err("forbidden host", 403);
        }
        if *req.method() == Method::Post {
            if !self.origin_ok(header(req, "Origin").as_deref()) {
                return err("cross-origin request refused", 403);
            }
            let ct = header(req, "Content-Type").unwrap_or_default();
            if !ct.to_ascii_lowercase().starts_with("application/json") {
                return err("Content-Type must be application/json", 415);
            }
        }
        let console = header(req, "X-MM-Token").as_deref() == Some(self.token.as_str());
        match self.route(req, console) {
            Ok(r) => r,
            Err(e) => {
                let m = e.to_string();
                let code = if m.starts_with(CONSOLE_ONLY) || m.contains("is blocked") {
                    403
                } else {
                    400
                };
                err(&m, code)
            }
        }
    }

    fn route(&self, req: &mut Request, console: bool) -> Res<Resp> {
        let url = req.url().to_string();
        let path = url.split('?').next().unwrap_or("/").to_string();
        let agent = header(req, "X-Agent")
            .map(|a| a.trim().to_string())
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| {
                if console {
                    "web-console".into()
                } else {
                    "http-client".into()
                }
            });
        let method = req.method().clone();
        let need_console = || -> Res<()> {
            if console {
                Ok(())
            } else {
                Err(CONSOLE_ONLY.into())
            }
        };
        // Raw values for the console only; everyone else gets the Parda-redacted view.
        let out = |conn: &rusqlite::Connection, mut v: Value| -> Res<Resp> {
            if !console {
                Redactor::load(conn)?.value(&mut v);
            }
            Ok(json_resp(&v, 200))
        };

        Ok(match (method, path.as_str()) {
            (Method::Get, "/") | (Method::Get, "/index.html") => {
                Response::from_string(INDEX.replace("__MM_TOKEN__", &self.token))
                    .with_header(hdr("Content-Type", "text/html; charset=utf-8"))
                    .with_header(hdr("Cache-Control", "no-store"))
                    .with_header(hdr("X-Frame-Options", "DENY"))
                    .with_header(hdr("X-Content-Type-Options", "nosniff"))
                    .with_header(hdr("Referrer-Policy", "no-referrer"))
                    .with_header(hdr(
                        "Content-Security-Policy",
                        "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
                    ))
            }
            (Method::Get, "/vendor/vis-network.min.js") => Response::from_string(VIS)
                .with_header(hdr("Content-Type", "application/javascript; charset=utf-8"))
                .with_header(hdr("Cache-Control", "public, max-age=86400"))
                .with_header(hdr("X-Content-Type-Options", "nosniff")),
            (Method::Get, "/api/state") => {
                let c = db::open()?;
                db::guard(&c, &agent, "http", "state")?;
                let mut v = query::state(&c)?;
                v["console"] = json!(console);
                out(&c, v)?
            }
            (Method::Get, "/api/stats") => {
                let c = db::open()?;
                db::guard(&c, &agent, "http", "stats")?;
                out(&c, query::stats(&c)?)?
            }
            (Method::Get, "/api/why") => {
                let c = db::open()?;
                db::guard(&c, &agent, "http", "why")?;
                let id: i64 = qs(&url, "id")
                    .and_then(|s| s.parse().ok())
                    .ok_or("id required")?;
                let v = query::why(&c, id)?;
                let text = query::render_why(&v);
                out(&c, json!({"data": v, "text": text}))?
            }
            (Method::Get, "/api/recall") => {
                let c = db::open()?;
                db::guard(&c, &agent, "http", "recall")?;
                let r = query::recall(
                    &c,
                    &qs(&url, "subject").unwrap_or_default(),
                    &qs(&url, "attribute").unwrap_or_default(),
                    qs(&url, "context").as_deref(),
                    qs(&url, "as_of").as_deref(),
                )?;
                db::touch_agent(&c, &agent, "http")?;
                db::log_event(
                    &c,
                    &agent,
                    "http",
                    "recall",
                    &url,
                    None,
                    r.answers.first().map(|a| a.fact.id),
                    None,
                )?;
                let text = query::render_recall(&r, !console);
                out(&c, json!({"data": r, "text": text}))?
            }
            (Method::Get, "/api/integrations") => {
                need_console()?;
                let list = if qs(&url, "check").is_some() {
                    setup::doctor()
                } else {
                    setup::integrations()
                };
                json_resp(&json!({"integrations": list}), 200)
            }
            (Method::Post, "/api/remember") => {
                let c = db::open()?;
                let claim: Claim = serde_json::from_value(body_json(req)?)?;
                let o = engine::remember(&c, &claim, &agent, "http")?;
                out(&c, serde_json::to_value(&o)?)?
            }
            (Method::Post, "/api/preview") => {
                let c = db::open()?;
                db::guard(&c, &agent, "http", "preview")?;
                let claim: Claim = serde_json::from_value(body_json(req)?)?;
                let o = engine::preview(&c, &claim, &agent, "http")?;
                out(&c, serde_json::to_value(&o)?)?
            }
            (Method::Post, "/api/review") => {
                need_console()?;
                let c = db::open()?;
                let b = body_json(req)?;
                let id = b["id"].as_i64().ok_or("id required")?;
                let accept = b["accept"]
                    .as_bool()
                    .ok_or("accept (true/false) required")?;
                let o = engine::review(&c, id, accept, &agent)?;
                json_resp(&serde_json::to_value(&o)?, 200)
            }
            (Method::Post, "/api/agents/block") => {
                need_console()?;
                let c = db::open()?;
                let b = body_json(req)?;
                let name = b["name"].as_str().ok_or("name required")?;
                let blocked = b["blocked"]
                    .as_bool()
                    .ok_or("blocked (true/false) required")?;
                if name == "web-console" {
                    return Err("the console itself cannot be blocked".into());
                }
                if db::set_agent_blocked(&c, name, blocked)? == 0 {
                    return Err(format!("unknown agent '{name}'").into());
                }
                let verb = if blocked { "blocked" } else { "unblocked" };
                db::log_event(
                    &c,
                    &agent,
                    "console",
                    if blocked { "block" } else { "unblock" },
                    name,
                    None,
                    None,
                    Some(&format!("agent '{name}' {verb} from the console")),
                )?;
                json_resp(&json!({"name": name, "blocked": blocked}), 200)
            }
            (Method::Post, "/api/privacy/scan") => {
                need_console()?;
                let b = body_json(req)?;
                let text = b["text"].as_str().ok_or("text required")?;
                if text.len() > 10_000 {
                    return Err("text too long (max 10,000 characters)".into());
                }
                let sh = crate::privacy::scan(text);
                json_resp(
                    &json!({
                        "enabled": crate::privacy::enabled(),
                        "status": crate::privacy::status(),
                        "found": sh.is_some(),
                        "kinds": sh.as_ref().map(|s| s.kinds.clone()).unwrap_or_default(),
                        "redacted": sh.map(|s| s.redacted).unwrap_or_else(|| text.to_string()),
                    }),
                    200,
                )
            }
            (Method::Post, "/api/integrations/connect") => {
                need_console()?;
                let rows = setup::configure(false)?;
                let results: Vec<Value> = rows
                    .iter()
                    .map(|(n, s)| json!({"name": n, "result": s}))
                    .collect();
                json_resp(
                    &json!({"results": results, "integrations": setup::integrations()}),
                    200,
                )
            }
            _ => err("not found", 404),
        })
    }
}

/// Serve the console and REST API on `127.0.0.1:port` (blocking).
pub fn serve(port: u16, open: bool) -> Res<()> {
    let addr = format!("127.0.0.1:{port}");
    let server = Server::http(&addr).map_err(|e| format!("cannot bind {addr}: {e}"))?;
    let ctx = Ctx {
        port,
        token: new_token(),
    };
    let url = format!("http://{addr}");
    println!(
        "MemoryMesh console  {url}\n  db       {}\n  privacy  {}\n  API      GET /api/state · /api/recall · /api/why · POST /api/remember · /api/preview (JSON)\n  (Ctrl+C to stop)",
        db::db_path().display(),
        crate::privacy::status()
    );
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
        let resp = ctx.handle(&mut req);
        let _ = req.respond(resp);
    }
    Ok(())
}
