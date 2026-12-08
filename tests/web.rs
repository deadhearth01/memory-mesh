//! The local web console and REST API, over real HTTP.

use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

fn http(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> (u16, String) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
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

#[test]
fn console_and_rest_api() {
    let dir = std::env::temp_dir().join(format!("memorymesh-web-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let _ = std::fs::remove_file(dir.join("mesh.db"));
    std::env::set_var("MEMORYMESH_DB", dir.join("mesh.db"));
    std::env::set_var("MEMORYMESH_PRIVACY", "off");
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    std::thread::spawn(move || memorymesh::web::serve(port, false).unwrap());
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let (code, html) = http(port, "GET", "/", &[], "");
    assert_eq!(code, 200);
    assert!(html.contains("MemoryMesh") && html.contains("vis-network"));

    let claim = |v: &str, at: &str| {
        json!({"subject":"srv","attribute":"py","value":v,"context":"prod","source":"ops","trust":0.9,"valid_from":at}).to_string()
    };
    let (code, body) = http(
        port,
        "POST",
        "/api/remember",
        &[("X-Agent", "web-agent")],
        &claim("3.10", "2026-01-01"),
    );
    assert_eq!(code, 200, "{body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["verdict"],
        "NEW"
    );
    let (_, body) = http(
        port,
        "POST",
        "/api/remember",
        &[("X-Agent", "web-agent")],
        &claim("3.12", "2026-03-01"),
    );
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["verdict"],
        "REPLACE"
    );

    let (code, body) = http(
        port,
        "GET",
        "/api/recall?subject=srv&attribute=py&context=prod&as_of=2026-02-01",
        &[],
        "",
    );
    assert_eq!(code, 200);
    let j: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(j["data"]["answers"][0]["fact"]["value"], "3.10");

    let (_, body) = http(port, "GET", "/api/state", &[], "");
    let st: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        st["facts"].as_array().unwrap().len(),
        2,
        "every memory is stored"
    );
    assert!(st["agents"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["name"] == "web-agent" && a["channel"] == "http"));
    assert!(st["events"].as_array().unwrap().len() >= 3);

    let (code, body) = http(port, "GET", "/api/why?id=1", &[], "");
    assert_eq!(code, 200);
    assert!(body.contains("lineage"));

    assert_eq!(http(port, "POST", "/api/remember", &[], "{not json").0, 400);
    assert_eq!(
        http(port, "POST", "/api/remember", &[], r#"{"subject":"x"}"#).0,
        400
    );
    assert_eq!(http(port, "GET", "/api/why?id=999", &[], "").0, 400);
    assert_eq!(http(port, "GET", "/nope", &[], "").0, 404);
}
