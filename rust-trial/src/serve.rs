//! The current screens over HTTP: ported commands run here, the rest go to the Go core. Local trial only.
use crate::Core;
use crate::util::*;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::sync::Arc;
use tiny_http::{Header, Method, Response, Server};

const SHIM: &str = r#"<script>
window.go={main:{App:{
 Commands:()=>fetch('/commands').then(r=>r.json()),
 Run:(id,params)=>fetch('/run/'+id,{method:'POST',body:params}).then(async r=>{const t=await r.text();if(!r.ok)throw t;return t}),
}}};
</script>"#;

/// Sends one request to the Go core's little HTTP door.
fn forward(go: &str, method: &str, path: &str, body: &str) -> Res<(u16, String)> {
    let mut s = std::net::TcpStream::connect(go)?;
    write!(s, "{method} {path} HTTP/1.0\r\nHost: {go}\r\nContent-Length: {}\r\n\r\n{body}", body.len())?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    let code = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(502);
    Ok((code, out.split_once("\r\n\r\n").map_or("", |x| x.1).to_string()))
}

fn handle(core: &Core, dist: &str, go: &str, method: &Method, url: &str, body: &str) -> (u16, Vec<u8>, &'static str) {
    let path = url.split('?').next().unwrap_or("/");
    if let Some(id) = path.strip_prefix("/run/") {
        let p: Value = serde_json::from_str(body).unwrap_or(json!({}));
        return match core.run(id, &p) {
            Some(Ok(v)) => { eprintln!("rust {id}"); (200, v.to_string().into_bytes(), "application/json") }
            Some(Err(e)) => (400, json!({"code": e.code, "message": e.message}).to_string().into_bytes(), "text/plain"),
            None => match forward(go, "POST", path, body) {
                Ok((c, b)) => (c, b.into_bytes(), "application/json"),
                Err(e) => (502, e.message.into_bytes(), "text/plain"),
            },
        };
    }
    if path == "/commands" {
        let (c, b) = forward(go, "GET", path, "").unwrap_or((502, String::new()));
        return (c, b.into_bytes(), "application/json");
    }
    let _ = method;
    let file = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
    if file.contains("..") { return (404, vec![], "text/plain") }
    let Ok(mut bytes) = std::fs::read(std::path::Path::new(dist).join(file)) else { return (404, vec![], "text/plain") };
    let kind = match file.rsplit('.').next().unwrap_or("") {
        "html" => "text/html; charset=utf-8", "js" | "mjs" => "text/javascript", "css" => "text/css", "svg" => "image/svg+xml",
        "png" => "image/png", "woff2" => "font/woff2", "json" => "application/json", _ => "application/octet-stream",
    };
    if file == "index.html" {
        bytes = String::from_utf8_lossy(&bytes).replacen("<head>", &format!("<head>{SHIM}"), 1).into_bytes();
    }
    (200, bytes, kind)
}

pub fn serve(core: Core, dist: &str, addr: &str, go: &str) -> Res<()> {
    let server = Server::http(addr).map_err(|e| Error::new("internal", e.to_string()))?;
    let core = Arc::new(core);
    for mut req in server.incoming_requests() {
        let (core, dist, go) = (core.clone(), dist.to_string(), go.to_string());
        std::thread::spawn(move || {
            let mut body = String::new();
            let _ = req.as_reader().read_to_string(&mut body);
            let (code, bytes, kind) = handle(&core, &dist, &go, req.method(), req.url(), &body);
            let header = Header::from_bytes("Content-Type", kind).unwrap();
            let _ = req.respond(Response::from_data(bytes).with_status_code(code).with_header(header));
        });
    }
    Ok(())
}
