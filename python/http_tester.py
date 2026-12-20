# -*- coding: utf-8 -*-
"""
HTTP Tester — мини-Postman: метод, заголовки, тело → ответ с кодом и временем.
Веб-интерфейс: http://localhost:5051
Закрыли вкладку — утилита выключается сама (heartbeat, ~15 сек).
"""
import ctypes
import json
import os
import ssl
import sys
import threading
import time
import urllib.request
import urllib.error
import webbrowser
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PORT = 5051
HEARTBEAT_TIMEOUT_SEC = 15
MAX_BODY = 200 * 1024
last_heartbeat = time.time()


def hide_console():
    if sys.platform.startswith("win"):
        try:
            ctypes.windll.user32.ShowWindow(ctypes.windll.kernel32.GetConsoleWindow(), 0)
        except Exception:
            pass


def do_request(method, url, headers, body, timeout):
    data = body.encode("utf-8") if body else None
    req = urllib.request.Request(url, data=data, method=method)
    for k, v in headers.items():
        req.add_header(k, v)
    if data and "Content-Type" not in headers:
        req.add_header("Content-Type", "application/json")
    ctx = ssl.create_default_context()
    started = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=timeout, context=ctx) as resp:
            raw = resp.read(MAX_BODY + 1)
            elapsed = round((time.perf_counter() - started) * 1000)
            return {
                "ok": True,
                "status": resp.status,
                "reason": resp.reason,
                "time_ms": elapsed,
                "headers": dict(resp.headers),
                "body": raw.decode("utf-8", errors="replace"),
                "truncated": len(raw) > MAX_BODY,
            }
    except urllib.error.HTTPError as exc:
        raw = exc.read(MAX_BODY + 1) if exc.fp else b""
        elapsed = round((time.perf_counter() - started) * 1000)
        return {
            "ok": True,  # ответ получен, просто с кодом ошибки
            "status": exc.code,
            "reason": exc.reason or "",
            "time_ms": elapsed,
            "headers": dict(exc.headers or {}),
            "body": raw.decode("utf-8", errors="replace"),
            "truncated": len(raw) > MAX_BODY,
        }
    except Exception as exc:
        return {"ok": False, "error": str(exc)[:300]}


HTML = r"""<!DOCTYPE html>
<html lang="ru"><head><meta charset="utf-8"><title>HTTP Tester</title>
<style>
  * { margin:0; padding:0; box-sizing:border-box; font-family:'Segoe UI',system-ui,sans-serif; }
  body { min-height:100vh; background: radial-gradient(1200px 600px at 20% 10%, #1b2a4a 0%, #0d1117 55%); color:#e6edf3; padding:24px; display:flex; justify-content:center; }
  .wrap { width:100%; max-width:900px; }
  .card { background:rgba(22,27,34,.92); border:1px solid #30363d; border-radius:16px; padding:28px; box-shadow:0 20px 60px rgba(0,0,0,.5); backdrop-filter:blur(8px); margin-bottom:16px; overflow:hidden; }
  h1 { font-size:22px; color:#79c0ff; margin-bottom:4px; }
  h2 { font-size:16px; color:#79c0ff; margin-bottom:12px; }
  .sub { color:#8b949e; font-size:13px; margin-bottom:20px; }
  label { font-size:12px; color:#8b949e; text-transform:uppercase; letter-spacing:.5px; display:block; margin-bottom:6px; }
  input[type=text], textarea, select { padding:10px 12px; background:#0d1117; border:1px solid #30363d; border-radius:8px; color:#e6edf3; font-size:14px; font-family:Consolas,monospace; }
  input:focus, textarea:focus, select:focus { outline:none; border-color:#388bfd; }
  .req-row { display:flex; gap:8px; margin-bottom:12px; }
  select { width:120px; }
  .req-row input { flex:1; }
  textarea { width:100%; min-height:70px; resize:vertical; margin-bottom:12px; }
  button.go { padding:11px 24px; border:none; border-radius:10px; font-size:14px; font-weight:600; cursor:pointer; color:#fff; background:linear-gradient(135deg,#1f6feb,#388bfd); }
  button.go:hover:not(:disabled) { background:linear-gradient(135deg,#388bfd,#58a6ff); }
  button.go:disabled { opacity:.5; }
  .status { font-size:20px; font-weight:700; font-family:Consolas,monospace; margin-right:16px; }
  .s2 { color:#3fb950; } .s3 { color:#79c0ff; } .s4 { color:#d29922; } .s5 { color:#f85149; }
  .meta { color:#8b949e; font-size:13.5px; }
  .body { background:#010409; border:1px solid #30363d; border-radius:8px; padding:14px; font-family:Consolas,monospace; font-size:12.5px; white-space:pre-wrap; word-break:break-all; max-height:380px; overflow:auto; color:#a5d6ff; }
  .hdrs { font-size:12px; color:#8b949e; font-family:Consolas,monospace; margin-bottom:12px; white-space:pre-wrap; }
  .err { color:#f85149; font-size:14px; margin-top:12px; }
  .pretty { margin-left:auto; padding:6px 12px; background:#21262d; border:1px solid #30363d; color:#c9d1d9; border-radius:8px; cursor:pointer; font-size:12.5px; }
</style></head><body>
<div class="wrap">
<div class="card">
  <h1>HTTP Tester</h1>
  <div class="sub">Проверка API: запрос → ответ сервера · всё локально (127.0.0.1)</div>
  <div class="req-row">
    <select id="method">
      <option>GET</option><option>POST</option><option>PUT</option>
      <option>PATCH</option><option>DELETE</option><option>HEAD</option>
    </select>
    <input type="text" id="url" placeholder="http://localhost:5032/api/...">
    <button class="go" id="go" onclick="send()">Отправить</button>
  </div>
  <label>Заголовки (по одному на строку: Имя: значение)</label>
  <textarea id="headers" placeholder="Authorization: Bearer ..."></textarea>
  <label>Тело запроса (для POST/PUT/PATCH)</label>
  <textarea id="body" placeholder='{"key": "value"}'></textarea>
  <div class="err" id="err"></div>
</div>
<div class="card" id="card-res" style="display:none">
  <h2>Ответ <button class="pretty" onclick="pretty()">форматировать JSON</button></h2>
  <div style="display:flex;align-items:baseline;margin-bottom:12px">
    <span class="status" id="status"></span>
    <span class="meta" id="meta"></span>
  </div>
  <div class="hdrs" id="hdrs"></div>
  <div class="body" id="resp"></div>
</div>
</div>
<script>
let RAW = '';
async function send(){
  const url = document.getElementById('url').value.trim();
  const err = document.getElementById('err');
  if(!url){ err.textContent = 'Введите URL'; return; }
  err.textContent = '';
  document.getElementById('go').disabled = true;
  const headers = {};
  document.getElementById('headers').value.split('\n').forEach(l => {
    const i = l.indexOf(':');
    if(i > 0) headers[l.slice(0, i).trim()] = l.slice(i + 1).trim();
  });
  try {
    const r = await (await fetch('/api/request', {method:'POST', headers:{'Content-Type':'application/json'},
      body: JSON.stringify({method: document.getElementById('method').value, url,
        headers, body: document.getElementById('body').value})})).json();
    if(!r.ok){ err.textContent = r.error; document.getElementById('card-res').style.display = 'none'; return; }
    RAW = r.body;
    const st = document.getElementById('status');
    st.textContent = r.status + ' ' + (r.reason || '');
    st.className = 'status s' + String(r.status)[0];
    document.getElementById('meta').textContent = r.time_ms + ' мс · ' + r.body.length + ' симв.' + (r.truncated ? ' (обрезано)' : '');
    document.getElementById('hdrs').textContent = Object.entries(r.headers).map(([k,v]) => k + ': ' + v).join('\n');
    document.getElementById('resp').textContent = r.body;
    document.getElementById('card-res').style.display = 'block';
  } finally {
    document.getElementById('go').disabled = false;
  }
}
function pretty(){
  try { document.getElementById('resp').textContent = JSON.stringify(JSON.parse(RAW), null, 2); }
  catch(e) {}
}
document.getElementById('url').addEventListener('keydown', e => { if(e.key === 'Enter') send(); });
setInterval(()=>fetch('/api/heartbeat'), 3000);
</script></body></html>"""


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def _send(self, data, ctype="application/json; charset=utf-8"):
        if isinstance(data, str):
            data = data.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def _json(self, obj):
        self._send(json.dumps(obj, ensure_ascii=False))

    def do_GET(self):
        global last_heartbeat
        path = self.path.split("?")[0]
        if path == "/":
            last_heartbeat = time.time()
            self._send(HTML, "text/html; charset=utf-8")
        elif path == "/api/heartbeat":
            last_heartbeat = time.time()
            self._json({"ok": True})
        else:
            self.send_response(404)
            self.end_headers()

    def do_POST(self):
        path = self.path.split("?")[0]
        if path != "/api/request":
            self.send_response(404)
            self.end_headers()
            return
        n = int(self.headers.get("Content-Length", 0) or 0)
        req = json.loads(self.rfile.read(n).decode("utf-8")) if n else {}
        url = req.get("url", "").strip()
        if not url.lower().startswith(("http://", "https://")):
            self._json({"ok": False, "error": "URL должен начинаться с http:// или https://"})
            return
        method = req.get("method", "GET")
        if method not in ("GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"):
            method = "GET"
        result = do_request(method, url, req.get("headers", {}) or {},
                            req.get("body", "") if method not in ("GET", "HEAD") else "",
                            timeout=30)
        self._json(result)


def main():
    hide_console()
    if not os.environ.get("EMBEDDED"):
        webbrowser.open(f"http://localhost:{PORT}")

    def watchdog():
        while True:
            time.sleep(3)
            if time.time() - last_heartbeat > HEARTBEAT_TIMEOUT_SEC:
                os._exit(0)

    threading.Thread(target=watchdog, daemon=True).start()
    ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()


if __name__ == "__main__":
    main()
