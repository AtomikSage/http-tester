# HTTP Tester

Mini-Postman: method, headers, request body, response with status code, timing, and JSON formatting.

**Two implementations:** Python (`python/`) and Rust single-exe (`rust/`, see **Releases**).

## Features
- GET/POST/PUT/PATCH/DELETE/HEAD with custom headers and body;
- Response status, headers, body, timing in ms, JSON pretty-print;
- Rust version: requests are performed via `curl.exe` (built into Windows 10+), console window hidden;
- Python version: no third-party dependencies — Python standard library only;
- Dark web UI on localhost (127.0.0.1);
- **Auto-shutdown**: close the tab — the app exits after ~15 seconds.

## Run

**Python** (port 5051): `python/Запуск.bat` or double-click `python/http_tester.py` → http://localhost:5051

**Rust** (port 5058): double-click `rust/http_tester.exe` (or download from **Releases**) → http://localhost:5058

Build from source:
```powershell
cd rust
cargo build --release --target x86_64-pc-windows-gnu
```

---

# HTTP Tester

Мини-Postman: метод, заголовки, тело запроса, ответ с кодом, временем и форматированием JSON.

**Две реализации:** Python (`python/`) и Rust — один `.exe` (`rust/`, см. **Releases**).

## Особенности
- GET/POST/PUT/PATCH/DELETE/HEAD со своими заголовками и телом;
- Статус, заголовки и тело ответа, время в мс, форматирование JSON;
- Rust-версия: запросы выполняет `curl.exe` (встроен в Windows 10+), без консольного окна;
- Python-версия: без сторонних зависимостей — только стандартная библиотека Python;
- Тёмный веб-интерфейс на localhost (127.0.0.1);
- **Автовыключение**: закрыли вкладку — программа завершится через ~15 секунд.

## Запуск

**Python** (порт 5051): `python/Запуск.bat` или двойной клик по `python/http_tester.py` → http://localhost:5051

**Rust** (порт 5058): двойной клик по `rust/http_tester.exe` (или скачайте из **Releases**) → http://localhost:5058

Сборка из исходников:
```powershell
cd rust
cargo build --release --target x86_64-pc-windows-gnu
```
