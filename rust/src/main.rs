#![windows_subsystem = "windows"]
//! HTTP Tester (Rust) — мини-Postman: метод, заголовки, тело → ответ с кодом и временем.
//! Запросы выполняет curl.exe (встроен в Windows 10+). Порт 5058.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const PORT: u16 = 5058;
const HEARTBEAT_TIMEOUT_SEC: u64 = 15;
const MAX_BODY: usize = 200 * 1024;
const HTML: &str = include_str!("index.html");

static LAST_BEAT: AtomicU64 = AtomicU64::new(0);

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn beat() {
    LAST_BEAT.store(now(), Ordering::Relaxed);
}

// ---------------- минимальный JSON ----------------

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Плоский парсер: достаёт строковое поле "key" из {"key": "value"}.
/// Поддерживает экранирование \" \\ \n \r \t \uXXXX.
fn json_get_str<'a>(src: &'a str, key: &str) -> Option<String> {
    let pat = format!("\"{}\"", key);
    let mut pos = src.find(&pat)? + pat.len();
    let bytes = src.as_bytes();
    while pos < bytes.len() && (bytes[pos] as char).is_whitespace() { pos += 1; }
    if pos >= bytes.len() || bytes[pos] != b':' { return None; }
    pos += 1;
    while pos < bytes.len() && (bytes[pos] as char).is_whitespace() { pos += 1; }
    if pos >= bytes.len() || bytes[pos] != b'"' { return None; }
    pos += 1;
    let mut out = String::new();
    let mut chars = src[pos..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Ok(cp) = u32::from_str_radix(&hex, 16) {
                        // суррогатные пары
                        if (0xD800..0xDC00).contains(&cp) {
                            let rest: String = chars.by_ref().take(6).collect();
                            if rest.starts_with("\\u") {
                                if let Ok(lo) = u32::from_str_radix(&rest[2..], 16) {
                                    let c = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                    out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
                                    continue;
                                }
                            }
                            out.push('\u{FFFD}');
                        } else {
                            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                        }
                    }
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

/// Разбор заголовков из JSON-объекта "headers": {"A": "b", "C": "d"}.
fn json_get_headers(src: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let pat = "\"headers\"";
    let mut pos = match src.find(pat) { Some(p) => p + pat.len(), None => return out };
    let bytes = src.as_bytes();
    while pos < bytes.len() && bytes[pos] != b'{' { pos += 1; }
    if pos >= bytes.len() { return out; }
    let inner_start = pos + 1;
    let mut depth = 1;
    let mut end = inner_start;
    let mut in_str = false;
    let mut esc = false;
    for (i, b) in src[inner_start..].bytes().enumerate() {
        if in_str {
            if esc { esc = false; } else if b == b'\\' { esc = true; } else if b == b'"' { in_str = false; }
        } else if b == b'"' { in_str = true; }
        else if b == b'{' { depth += 1; }
        else if b == b'}' { depth -= 1; if depth == 0 { end = inner_start + i; break; } }
    }
    let inner = &src[inner_start..end];
    // ищем пары "k": "v"
    let mut rest = inner;
    loop {
        let q1 = match rest.find('"') { Some(q) => q, None => break };
        let after = &rest[q1 + 1..];
        let q2 = match after.find('"') { Some(q) => q, None => break };
        let key = &after[..q2];
        let tail = &after[q2 + 1..];
        let colon = match tail.find(':') { Some(c) => c, None => break };
        let tail2 = &tail[colon + 1..];
        let v1 = match tail2.find('"') { Some(q) => q, None => break };
        let after2 = &tail2[v1 + 1..];
        // значение может содержать \"
        let mut vlen = 0;
        let ab = after2.as_bytes();
        while vlen < ab.len() {
            if ab[vlen] == b'"' && (vlen == 0 || ab[vlen - 1] != b'\\') { break; }
            vlen += 1;
        }
        if vlen >= ab.len() { break; }
        let val = &after2[..vlen];
        out.push((key.to_string(), val.replace("\\\"", "\"").replace("\\\\", "\\")));
        rest = &after2[vlen + 1..];
    }
    out
}

// ---------------- HTTP через curl.exe ----------------

struct CurlResult {
    status: u16,
    reason: String,
    time_ms: u128,
    headers: Vec<(String, String)>,
    body: String,
    truncated: bool,
}

fn do_request(method: &str, url: &str, headers: &[(String, String)], body: &str) -> Result<CurlResult, String> {
    let mut cmd = Command::new("curl.exe");
    cmd.arg("-sS")
        .arg("-i")              // заголовки ответа в stdout
        .arg("--max-time").arg("30")
        .arg("-X").arg(method)
        .arg("-w").arg("\n__CURL_TIME__%{time_total}")
        .arg(url);
    for (k, v) in headers {
        if !k.trim().is_empty() {
            cmd.arg("-H").arg(format!("{}: {}", k.trim(), v.trim()));
        }
    }
    if !body.is_empty() && method != "GET" && method != "HEAD" {
        cmd.arg("--data-raw").arg(body);
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("content-type")) {
            cmd.arg("-H").arg("Content-Type: application/json");
        }
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW

    let started = Instant::now();
    let output = cmd.output().map_err(|e| format!("Не удалось запустить curl.exe: {}", e))?;
    let elapsed = started.elapsed().as_millis();

    if !output.status.success() && output.stdout.is_empty() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() { "Сервер недоступен".into() } else { err });
    }

    let raw = String::from_utf8_lossy(&output.stdout).to_string();
    let (raw, time_ms) = match raw.rfind("\n__CURL_TIME__") {
        Some(p) => {
            let t = &raw[p + 14..];
            let secs: f64 = t.trim().parse().unwrap_or(0.0);
            (raw[..p].to_string(), (secs * 1000.0) as u128)
        }
        None => (raw, elapsed),
    };

    // отделяем заголовки от тела (может быть несколько блоков при редиректах — берём последний)
    let mut head = "";
    let mut body = raw.as_str();
    let mut rest = raw.as_str();
    while let Some(p) = rest.find("\r\n\r\n") {
        head = &rest[..p];
        body = &rest[p + 4..];
        if !body.starts_with("HTTP/") { break; }
        rest = body;
    }

    let mut status = 0u16;
    let mut reason = String::new();
    let mut resp_headers: Vec<(String, String)> = Vec::new();
    for (i, line) in head.lines().enumerate() {
        if i == 0 {
            let mut parts = line.splitn(3, ' ');
            parts.next(); // HTTP/1.1
            status = parts.next().unwrap_or("0").parse().unwrap_or(0);
            reason = parts.next().unwrap_or("").to_string();
        } else if let Some(c) = line.find(':') {
            resp_headers.push((line[..c].trim().to_string(), line[c + 1..].trim().to_string()));
        }
    }

    let truncated = body.len() > MAX_BODY;
    let body = if truncated { body[..MAX_BODY].to_string() } else { body.to_string() };

    Ok(CurlResult { status, reason, time_ms, headers: resp_headers, body, truncated })
}

// ---------------- HTTP-сервер ----------------

fn read_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut headers_end = None;
    let mut content_len = 0usize;
    loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 { break; }
        buf.extend_from_slice(&chunk[..n]);
        if headers_end.is_none() {
            if let Some(p) = find_subslice(&buf, b"\r\n\r\n") {
                headers_end = Some(p);
                let head = String::from_utf8_lossy(&buf[..p]);
                for line in head.lines() {
                    let l = line.to_lowercase();
                    if l.starts_with("content-length:") {
                        content_len = l[15..].trim().parse().unwrap_or(0);
                    }
                }
            }
        }
        if let Some(p) = headers_end {
            if buf.len() >= p + 4 + content_len { break; }
        }
        if buf.len() > 10 * 1024 * 1024 { break; }
    }
    let p = headers_end?;
    let head = String::from_utf8_lossy(&buf[..p]).to_string();
    let first = head.lines().next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let body = buf[p + 4..].to_vec();
    Some((method, path, body))
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn respond(stream: &mut TcpStream, status: u16, ctype: &str, body: &str) {
    let resp = format!(
        "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
        status, ctype, body.len(), body
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn handle(mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(35)));
    let (method, path, body) = match read_request(&mut stream) {
        Some(r) => r,
        None => return,
    };
    let path = path.split('?').next().unwrap_or("/").to_string();
    match (method.as_str(), path.as_str()) {
        ("GET", "/") => {
            beat();
            respond(&mut stream, 200, "text/html; charset=utf-8", HTML);
        }
        ("GET", "/api/heartbeat") => {
            beat();
            respond(&mut stream, 200, "application/json; charset=utf-8", "{\"ok\":true}");
        }
        ("POST", "/api/request") => {
            let text = String::from_utf8_lossy(&body);
            let url = json_get_str(&text, "url").unwrap_or_default();
            let method = json_get_str(&text, "method").unwrap_or_else(|| "GET".into());
            let req_body = json_get_str(&text, "body").unwrap_or_default();
            let headers = json_get_headers(&text);

            if !url.to_lowercase().starts_with("http://") && !url.to_lowercase().starts_with("https://") {
                respond(&mut stream, 200, "application/json; charset=utf-8",
                        "{\"ok\":false,\"error\":\"URL должен начинаться с http:// или https://\"}");
                return;
            }
            let method = match method.as_str() {
                "GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" => method.as_str(),
                _ => "GET",
            };
            match do_request(method, &url, &headers, &req_body) {
                Ok(r) => {
                    let hdrs: Vec<String> = r.headers.iter()
                        .map(|(k, v)| format!("\"{}\":\"{}\"", json_escape(k), json_escape(v)))
                        .collect();
                    let json = format!(
                        "{{\"ok\":true,\"status\":{},\"reason\":\"{}\",\"time_ms\":{},\"headers\":{{{}}},\"body\":\"{}\",\"truncated\":{}}}",
                        r.status, json_escape(&r.reason), r.time_ms,
                        hdrs.join(","), json_escape(&r.body), r.truncated
                    );
                    respond(&mut stream, 200, "application/json; charset=utf-8", &json);
                }
                Err(e) => {
                    respond(&mut stream, 200, "application/json; charset=utf-8",
                            &format!("{{\"ok\":false,\"error\":\"{}\"}}", json_escape(&e)));
                }
            }
        }
        _ => respond(&mut stream, 404, "text/plain", "not found"),
    }
}

fn main() {
    beat();
    if std::env::var("EMBEDDED").is_err() {
        let _ = Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &format!("http://localhost:{}", PORT)])
            .spawn();
    }

    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(3));
        if now().saturating_sub(LAST_BEAT.load(Ordering::Relaxed)) > HEARTBEAT_TIMEOUT_SEC {
            std::process::exit(0);
        }
    });

    let listener = TcpListener::bind(("127.0.0.1", PORT)).expect("bind");
    for stream in listener.incoming() {
        if let Ok(s) = stream {
            std::thread::spawn(move || handle(s));
        }
    }
}

