//! `ferritex serve`: the HTTP/1.1 server behind the live studio (`web/index.html`)
//! and the VS Code extension.
//!
//! It listens on 127.0.0.1 only and is meant for the local user alone:
//!
//! * A request must carry `Host: 127.0.0.1:PORT` or `Host: localhost:PORT` (against
//!   DNS rebinding), and an `Origin` header, when present, must be one of those two
//!   origins (against cross-site request forgery). Cross-site subresource requests,
//!   recognized by `Sec-Fetch-Site`, are refused as well, and no CORS headers are
//!   sent, so other web pages can neither change the server's state nor read its
//!   responses.
//! * The document, and every `/vfs/` request, can read only files under the
//!   document's directory and the TeX Live trees (`NativeVfs::new_confined`).
//! * Requests are limited in size and time, and concurrent connections are capped.
//! * GET and HEAD never change state; the endpoints that do take POST.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, TcpListener, TcpStream};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ferritex_layout::IncrementalEngine;
use ferritex_pdf::write_pdf_with_fonts;
use ferritex_render::{
    push_json_escaped, serialize_live_delta_json_with_vfs, synctex_forward_json,
    synctex_inverse_json, write_synctex,
};
use ferritex_vfs::native::NativeVfs;
use ferritex_vm::{ResourceLimits, ENGINE_THREAD_STACK};

const EMBEDDED_STUDIO_HTML: &str = include_str!("../../../web/index.html");
const EMBEDDED_WORKER_JS: &str = include_str!("../../../web/worker.js");

/// Largest request header section (request line plus header fields) accepted.
const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Largest request body accepted.
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;
/// Connections served at once; further connections are answered with 503.
const MAX_CONNECTIONS: usize = 32;
/// Time allowed for a request header to arrive, counted from when the server starts
/// waiting for it, so it also closes idle keep-alive connections.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// Time allowed for a request body to arrive.
const BODY_TIMEOUT: Duration = Duration::from_secs(30);
/// Time allowed for writing a response.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

struct SharedStudioState {
    vfs: NativeVfs,
    examples_vfs: NativeVfs,
    engine: IncrementalEngine,
    initial_source: String,
    source: String,
    filename: String,
    cached_bundle: Option<Arc<[u8]>>,
}

struct Studio {
    state: Mutex<SharedStudioState>,
    /// The port actually bound, which the Host and Origin checks expect.
    port: u16,
}

pub fn run_live_server(
    initial_source: String,
    root_dir: &Path,
    port: u16,
    limits: ResourceLimits,
) -> io::Result<()> {
    // Bind before anything else: the ready line below must only appear once the port
    // is ours, because the VS Code extension takes it as the signal to connect.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .map_err(|e| io::Error::new(e.kind(), format!("cannot listen on 127.0.0.1:{port}: {e}")))?;
    let port = listener.local_addr()?.port();

    let vfs = NativeVfs::new_confined(root_dir);
    let examples_vfs = NativeVfs::new_confined("examples");
    let mut engine = IncrementalEngine::new(&vfs);
    engine.limits = limits;
    vfs.refresh();
    let cold_upd = engine.compile_cold(initial_source.as_bytes(), &vfs);
    println!(
        "Ferritex Pure-WASM + Native Live Studio ready on http://127.0.0.1:{port}\n  Loaded {} real TeX Live .tfm fonts | Initial cold compile: {} pages in {:.2} ms",
        engine.fonts.loaded_real_tfms,
        cold_upd.stats.total_pages,
        cold_upd.stats.timings.total_compile_us as f64 / 1000.0
    );
    let shown_root = std::fs::canonicalize(root_dir).unwrap_or_else(|_| root_dir.to_path_buf());
    println!(
        "  Documents can read files under {} and the TeX Live trees only.",
        shown_root.display()
    );
    let _ = io::stdout().flush();

    let studio = Arc::new(Studio {
        state: Mutex::new(SharedStudioState {
            vfs,
            examples_vfs,
            engine,
            initial_source: initial_source.clone(),
            source: initial_source,
            filename: String::from("manuscript.tex"),
            cached_bundle: None,
        }),
        port,
    });

    let active = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming() {
        let stream = match conn {
            Ok(stream) => stream,
            Err(_) => {
                // E.g. out of file descriptors: back off instead of spinning.
                std::thread::sleep(Duration::from_millis(50));
                continue;
            }
        };
        let Some(slot) = ConnectionSlot::acquire(&active, MAX_CONNECTIONS) else {
            refuse_busy(stream);
            continue;
        };
        let studio = Arc::clone(&studio);
        // If the thread cannot be spawned, the closure is dropped, and with it the
        // slot and the stream.
        // Connections compile documents: give them the engine's stack (see `ResourceLimits`).
        let _ = std::thread::Builder::new()
            .name(String::from("ferritex-http"))
            .stack_size(ENGINE_THREAD_STACK)
            .spawn(move || {
                let _slot = slot;
                serve_connection(&stream, &studio);
            });
    }
    Ok(())
}

/// One of the [`MAX_CONNECTIONS`] connection slots; released on drop.
struct ConnectionSlot(Arc<AtomicUsize>);

impl ConnectionSlot {
    fn acquire(active: &Arc<AtomicUsize>, max: usize) -> Option<Self> {
        let mut current = active.load(Ordering::Acquire);
        loop {
            if current >= max {
                return None;
            }
            match active.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Self(Arc::clone(active))),
                Err(actual) => current = actual,
            }
        }
    }
}

impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Answers a connection beyond the cap with 503, on the accepting thread. It waits
/// briefly for the request first: closing a socket with unread input resets it,
/// which can destroy the answer before the client reads it.
fn refuse_busy(stream: TcpStream) {
    let patience = Duration::from_millis(50);
    let _ = stream.set_read_timeout(Some(patience));
    let mut sink = [0u8; 8192];
    let _ = (&stream).read(&mut sink);
    let response = Response::text(
        "503 Service Unavailable",
        "server busy: too many open connections, try again shortly",
    );
    let _ = send_response(&stream, &response, false, false, patience);
    let _ = stream.shutdown(Shutdown::Write);
    let _ = (&stream).read(&mut sink);
}

/// Serves the requests of one connection until it is closed, times out or fails.
fn serve_connection(stream: &TcpStream, studio: &Studio) {
    let _ = stream.set_nodelay(true);
    let mut reader = RequestReader::new(DeadlineReader {
        stream,
        deadline: Instant::now(),
    });
    loop {
        reader.get_mut().deadline = Instant::now() + HEADER_TIMEOUT;
        let head = match reader.read_head() {
            Ok(Some(head)) => head,
            // Closed by the client, or idle too long between requests.
            Ok(None) | Err(HttpError::Io) => return,
            Err(HttpError::Timeout) if reader.buffered() == 0 => return,
            Err(err) => return refuse(stream, &err.response(), false),
        };
        let head_only = head.method == "HEAD";
        if let Err(reason) = check_request_origin(&head, studio.port) {
            return refuse(stream, &Response::text("403 Forbidden", reason), head_only);
        }
        if head.expect_continue && head.content_length > 0 {
            let deadline = Instant::now() + WRITE_TIMEOUT;
            if write_all_by(stream, b"HTTP/1.1 100 Continue\r\n\r\n", deadline).is_err() {
                return;
            }
        }
        reader.get_mut().deadline = Instant::now() + BODY_TIMEOUT;
        let body = match reader.read_body(head.content_length) {
            Ok(body) => body,
            Err(err @ HttpError::Timeout) => return refuse(stream, &err.response(), head_only),
            Err(_) => return,
        };

        let response = catch_unwind(AssertUnwindSafe(|| handle_request(&head, &body, studio)))
            .unwrap_or_else(|_| {
                let msg = "internal error while handling the request; see the server log";
                Response::text("500 Internal Server Error", msg).closing()
            });
        let keep_alive = head.keep_alive && !response.close;
        let sent = send_response(stream, &response, head_only, keep_alive, WRITE_TIMEOUT);
        if sent.is_err() || !keep_alive {
            let _ = stream.shutdown(Shutdown::Write);
            return;
        }
    }
}

/// Sends a final error response and closes the connection. Unread request bytes
/// are drained for a moment, so that closing does not reset the connection before
/// the client has read the response.
fn refuse(stream: &TcpStream, response: &Response, head_only: bool) {
    if send_response(stream, response, head_only, false, WRITE_TIMEOUT).is_err() {
        return;
    }
    let _ = stream.shutdown(Shutdown::Write);
    let mut drain = DeadlineReader {
        stream,
        deadline: Instant::now() + Duration::from_secs(1),
    };
    let mut sink = [0u8; 16 * 1024];
    let mut drained = 0usize;
    while drained < 1024 * 1024 {
        match drain.read(&mut sink) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

// ---------------------------------------------------------------------------
// Routing
// ---------------------------------------------------------------------------

const READ_ONLY: &str = "GET, HEAD, OPTIONS";
const ACTION: &str = "POST, OPTIONS";

/// The methods a path supports, or `None` for an unknown path.
fn allowed_methods(path: &str) -> Option<&'static str> {
    match path {
        "/"
        | "/index.html"
        | "/worker.js"
        | "/ferritex_wasm.wasm"
        | "/texlive-core.ftxbundle"
        | "/api/synctex/forward"
        | "/api/synctex/inverse"
        | "/api/synctex/file"
        | "/api/pdf" => Some(READ_ONLY),
        "/api/compile" | "/api/init" | "/api/template" => Some(ACTION),
        "*" => Some("GET, HEAD, POST, OPTIONS"),
        p if p.starts_with("/vfs/") => Some(READ_ONLY),
        _ => None,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Dispatch {
    Handle,
    Options(&'static str),
    MethodNotAllowed(&'static str),
    NotImplemented,
    NotFound,
}

fn dispatch(method: &str, path: &str) -> Dispatch {
    const KNOWN: [&str; 9] = [
        "GET", "HEAD", "POST", "PUT", "DELETE", "CONNECT", "OPTIONS", "TRACE", "PATCH",
    ];
    if !KNOWN.contains(&method) {
        return Dispatch::NotImplemented;
    }
    let Some(allow) = allowed_methods(path) else {
        return Dispatch::NotFound;
    };
    if method == "OPTIONS" {
        Dispatch::Options(allow)
    } else if path == "*" {
        Dispatch::NotFound
    } else if allow.split(", ").any(|m| m == method) {
        Dispatch::Handle
    } else {
        Dispatch::MethodNotAllowed(allow)
    }
}

fn handle_request(head: &RequestHead, body: &[u8], studio: &Studio) -> Response {
    match dispatch(&head.method, &head.path) {
        Dispatch::NotImplemented => Response::text("501 Not Implemented", "method not implemented"),
        Dispatch::NotFound => Response::text("404 Not Found", "Not Found"),
        Dispatch::MethodNotAllowed(allow) => {
            Response::text("405 Method Not Allowed", "method not allowed here").with_allow(allow)
        }
        Dispatch::Options(allow) => Response::no_content().with_allow(allow),
        Dispatch::Handle if head.method == "POST" => {
            handle_post(&head.path, &head.query, body, studio)
        }
        Dispatch::Handle => handle_get(&head.path, &head.query, studio),
    }
}

/// GET and HEAD: these never change the studio's state.
fn handle_get(path: &str, query: &str, studio: &Studio) -> Response {
    match path {
        "/" | "/index.html" => {
            let ct = "text/html; charset=utf-8";
            match std::fs::read("web/index.html") {
                Ok(html) => Response::ok(ct, Body::Owned(html)),
                Err(_) => Response::ok(ct, Body::Static(EMBEDDED_STUDIO_HTML.as_bytes())),
            }
        }
        "/worker.js" => {
            let ct = "application/javascript; charset=utf-8";
            match std::fs::read("web/worker.js") {
                Ok(js) => Response::ok(ct, Body::Owned(js)),
                Err(_) => Response::ok(ct, Body::Static(EMBEDDED_WORKER_JS.as_bytes())),
            }
        }
        "/ferritex_wasm.wasm" => {
            let wasm_cands = [
                "web/ferritex_wasm.wasm",
                "target/wasm32-unknown-unknown/release/ferritex_wasm.wasm",
                "target/wasm32-unknown-unknown/debug/ferritex_wasm.wasm",
            ];
            match wasm_cands.iter().find_map(|cand| std::fs::read(cand).ok()) {
                Some(wasm) => Response::ok("application/wasm", Body::Owned(wasm)),
                None => Response::text("404 Not Found", "ferritex_wasm.wasm not built yet"),
            }
        }
        "/texlive-core.ftxbundle" => {
            let ct = "application/octet-stream";
            if let Ok(bundle) = std::fs::read("web/texlive-core.ftxbundle") {
                return Response::ok(ct, Body::Owned(bundle));
            }
            let mut guard = lock_state(studio);
            let st = &mut *guard;
            let bundle = match &st.cached_bundle {
                Some(existing) => Arc::clone(existing),
                None => {
                    let (bundle, _, _, _) = crate::build_core_texlive_bundle(&st.vfs, true);
                    let bytes: Arc<[u8]> = Arc::from(bundle.to_bytes().into_boxed_slice());
                    st.cached_bundle = Some(Arc::clone(&bytes));
                    bytes
                }
            };
            Response::ok(ct, Body::Shared(bundle))
        }
        "/api/synctex/forward" => {
            let line = query_param(query, "line")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1);
            let json = synctex_forward_json(lock_state(studio).engine.pages(), line);
            Response::json(json)
        }
        "/api/synctex/inverse" => {
            let page = query_param(query, "page")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            let x = query_param(query, "x")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0);
            let y = query_param(query, "y")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0);
            let json = synctex_inverse_json(lock_state(studio).engine.pages(), page, x, y);
            Response::json(json)
        }
        "/api/synctex/file" => {
            let synctex = {
                let st = lock_state(studio);
                write_synctex(&st.filename, st.engine.pages())
            };
            Response::ok("text/plain; charset=utf-8", Body::Owned(synctex))
        }
        "/api/pdf" => {
            let pdf = {
                let st = lock_state(studio);
                let vfs = active_vfs(&st.vfs, &st.examples_vfs, &st.filename);
                write_pdf_with_fonts(st.engine.pages(), Some(&st.engine.fonts), Some(vfs))
            };
            Response::ok("application/pdf", Body::Owned(pdf))
        }
        p => match p.strip_prefix("/vfs/") {
            Some(asset) => serve_vfs_asset(&percent_decode(asset, false), studio),
            None => Response::text("404 Not Found", "Not Found"),
        },
    }
}

/// `/vfs/<asset>`: a file from the document's directory (or `examples/`) or from the
/// TeX Live trees, for the WASM worker. The VFS confines the lookup.
fn serve_vfs_asset(asset: &str, studio: &Studio) -> Response {
    let found = {
        let st = lock_state(studio);
        // Look at the disk as it is now, not as earlier failed lookups saw it.
        st.vfs.refresh();
        st.examples_vfs.refresh();
        st.vfs
            .resolve_asset_for_http(asset)
            .or_else(|| st.examples_vfs.resolve_asset_for_http(asset))
    };
    match found {
        Some((mime, bytes)) => Response::ok(mime, Body::Shared(bytes)),
        None => Response::text("404 Not Found", "Asset Not Found"),
    }
}

/// POST: the endpoints that change the studio's state.
fn handle_post(path: &str, query: &str, body: &[u8], studio: &Studio) -> Response {
    match path {
        "/api/compile" => {
            let t0 = Instant::now();
            let cold = query_param(query, "cold").as_deref() == Some("1");
            let source = String::from_utf8_lossy(body).into_owned();
            let (delta_json, render_us) = {
                let mut guard = lock_state(studio);
                let st = &mut *guard;
                st.source = source;
                compile_current(st, cold)
            };
            let e2e_us = t0.elapsed().as_micros() as u64;
            Response::json(format!(
                r#"{{"e2e_us":{e2e_us},"render_us":{render_us},"payload":{delta_json}}}"#
            ))
        }
        "/api/init" => {
            let mut guard = lock_state(studio);
            let st = &mut *guard;
            let (delta_json, render_us) = compile_current(st, true);
            let mut resp = String::with_capacity(st.source.len() + delta_json.len() + 96);
            resp.push_str(r#"{"filename":""#);
            push_json_escaped(&mut resp, &st.filename);
            resp.push_str(r#"","source":""#);
            push_json_escaped(&mut resp, &st.source);
            resp.push_str(r#"","render_us":"#);
            resp.push_str(&render_us.to_string());
            resp.push_str(r#","payload":"#);
            resp.push_str(&delta_json);
            resp.push('}');
            Response::json(resp)
        }
        "/api/template" => {
            let name = query_param(query, "name").unwrap_or_else(|| String::from("init"));
            let loaded = load_template(&name);
            let (filename, source) = {
                let mut st = lock_state(studio);
                let (filename, source) = loaded
                    .unwrap_or_else(|| (String::from("manuscript.tex"), st.initial_source.clone()));
                st.filename = filename.clone();
                st.source = source.clone();
                (filename, source)
            };
            let mut resp = String::with_capacity(source.len() + 96);
            resp.push_str(r#"{"filename":""#);
            push_json_escaped(&mut resp, &filename);
            resp.push_str(r#"","source":""#);
            push_json_escaped(&mut resp, &source);
            resp.push_str(r#""}"#);
            Response::json(resp)
        }
        _ => Response::text("404 Not Found", "Not Found"),
    }
}

/// The built-in templates: `(filename, source)`, or `None` for the initial document.
fn load_template(name: &str) -> Option<(String, String)> {
    let file = match name {
        "quantum" => "arxiv_quantum_algo.tex",
        "ml" => "arxiv_ml_twocol.tex",
        "math" => "arxiv_math_paper.tex",
        "benchmark" => {
            let source = crate::paper_gen::generate_arxiv_benchmark_paper(16, "2.0mm");
            return Some((String::from("arxiv_benchmark.tex"), source));
        }
        _ => return None,
    };
    let source = std::fs::read_to_string(Path::new("examples").join(file)).ok()?;
    Some((String::from(file), source))
}

/// The `examples/` templates (`arxiv_*.tex`) read their figures and `.bbl` files from
/// there; any other document reads from its own directory.
fn active_vfs<'a>(
    vfs: &'a NativeVfs,
    examples_vfs: &'a NativeVfs,
    filename: &str,
) -> &'a NativeVfs {
    if filename.starts_with("arxiv_") && examples_vfs.root_dir().is_dir() {
        examples_vfs
    } else {
        vfs
    }
}

/// Compiles `st.source` and serializes the page delta: `(delta_json, render_us)`.
fn compile_current(st: &mut SharedStudioState, cold: bool) -> (String, u64) {
    let vfs = active_vfs(&st.vfs, &st.examples_vfs, &st.filename);
    // Files may have been edited or created since the last compile.
    vfs.refresh();
    let source = st.source.as_bytes();
    let upd = if cold {
        st.engine.compile_cold(source, vfs)
    } else {
        st.engine.compile_incremental(source, vfs)
    };
    let mut render_us = 0u64;
    let delta_json =
        serialize_live_delta_json_with_vfs(&upd, st.engine.pages(), Some(vfs), &mut render_us);
    (delta_json, render_us)
}

/// Locks the studio state. If a handler panicked while holding the lock, the engine
/// may be half-updated, so it is replaced by a fresh one rather than failing every
/// later request on the poisoned mutex.
fn lock_state(studio: &Studio) -> MutexGuard<'_, SharedStudioState> {
    match studio.state.lock() {
        Ok(guard) => guard,
        Err(poisoned) => {
            let mut guard = poisoned.into_inner();
            studio.state.clear_poison();
            let st = &mut *guard;
            let limits = st.engine.limits;
            st.engine = IncrementalEngine::new(&st.vfs);
            st.engine.limits = limits;
            st.cached_bundle = None;
            guard
        }
    }
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v, true));
            }
        }
    }
    None
}

/// Decodes `%XX` escapes; `plus_is_space` also turns `+` into a space, which is right
/// for query strings but not for paths.
fn percent_decode(input: &str, plus_is_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        } else if bytes[i] == b'+' && plus_is_space {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Cross-origin defence
// ---------------------------------------------------------------------------

/// The hosts the server answers to, as `name:port` (or bare `name` on port 80).
fn host_allowed(host: &str, port: u16) -> bool {
    let host = host.to_ascii_lowercase();
    ["127.0.0.1", "localhost"]
        .iter()
        .any(|name| host == format!("{name}:{port}") || (port == 80 && host == *name))
}

/// The origins of the server's own pages.
fn origin_allowed(origin: &str, port: u16) -> bool {
    let origin = origin.to_ascii_lowercase();
    ["127.0.0.1", "localhost"].iter().any(|name| {
        origin == format!("http://{name}:{port}")
            || (port == 80 && origin == format!("http://{name}"))
    })
}

/// Accepts a request only from the server's own pages or from a local client that
/// is not a browser (no `Origin`, no `Sec-Fetch-Site`, such as the VS Code extension
/// or curl). Returns the reason for refusing it otherwise.
fn check_request_origin(head: &RequestHead, port: u16) -> Result<(), &'static str> {
    let host = head.header("host").ok_or("missing Host header")?;
    if !host_allowed(host, port) {
        return Err("Host header must be 127.0.0.1:PORT or localhost:PORT");
    }
    if let Some(origin) = head.header("origin") {
        if !origin_allowed(origin, port) {
            return Err("cross-origin requests are not allowed");
        }
    }
    // Browsers send Sec-Fetch-Site on every request, including the GET subresource
    // loads (images, scripts, frames) that carry no Origin header. Of the cross-site
    // ones only a top-level navigation is let through, so that following a link to
    // the studio works; it shows the response to the user, not to the linking page.
    if let Some(site) = head.header("sec-fetch-site") {
        if !site.eq_ignore_ascii_case("same-origin") && !site.eq_ignore_ascii_case("none") {
            let mode = head.header("sec-fetch-mode").unwrap_or("");
            let dest = head.header("sec-fetch-dest").unwrap_or("document");
            let navigation = matches!(head.method.as_str(), "GET" | "HEAD")
                && mode.eq_ignore_ascii_case("navigate")
                && dest.eq_ignore_ascii_case("document");
            if !navigation {
                return Err("cross-site requests are not allowed");
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// HTTP/1.1 request reading
// ---------------------------------------------------------------------------

/// A parsed request line and header section.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RequestHead {
    method: String,
    /// The path part of the request target, still percent-encoded.
    path: String,
    query: String,
    /// Header fields in order, with lowercased names.
    headers: Vec<(String, String)>,
    /// Length of the body that follows (0 when there is none).
    content_length: usize,
    keep_alive: bool,
    expect_continue: bool,
}

impl RequestHead {
    /// The first value of the header `name` (lowercase).
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug)]
enum HttpError {
    /// The connection failed; nothing can be answered.
    Io,
    Timeout,
    BadRequest(&'static str),
    HeaderTooLarge,
    LengthRequired,
    PayloadTooLarge,
    ExpectationFailed,
    NotImplemented(&'static str),
    VersionNotSupported,
}

impl HttpError {
    fn status(&self) -> &'static str {
        match self {
            HttpError::Io | HttpError::BadRequest(_) => "400 Bad Request",
            HttpError::Timeout => "408 Request Timeout",
            HttpError::HeaderTooLarge => "431 Request Header Fields Too Large",
            HttpError::LengthRequired => "411 Length Required",
            HttpError::PayloadTooLarge => "413 Content Too Large",
            HttpError::ExpectationFailed => "417 Expectation Failed",
            HttpError::NotImplemented(_) => "501 Not Implemented",
            HttpError::VersionNotSupported => "505 HTTP Version Not Supported",
        }
    }

    /// The response that reports this error; the connection is closed after it.
    fn response(&self) -> Response {
        let message = match self {
            HttpError::Io => "connection error",
            HttpError::BadRequest(reason) | HttpError::NotImplemented(reason) => reason,
            HttpError::Timeout => "the request did not arrive in time",
            HttpError::HeaderTooLarge => "the request header is larger than 64 KiB",
            HttpError::LengthRequired => "a request body needs a Content-Length header",
            HttpError::PayloadTooLarge => "the request body is larger than 16 MiB",
            HttpError::ExpectationFailed => "only Expect: 100-continue is supported",
            HttpError::VersionNotSupported => "only HTTP/1.0 and HTTP/1.1 are supported",
        };
        Response::text(self.status(), message).closing()
    }
}

/// Reads HTTP/1.x requests from a byte stream. Bytes read past the end of one
/// request stay buffered for the next, so pipelined requests are not lost.
struct RequestReader<R> {
    inner: R,
    buf: Vec<u8>,
}

impl<R: Read> RequestReader<R> {
    fn new(inner: R) -> Self {
        Self {
            inner,
            buf: Vec::new(),
        }
    }

    fn get_mut(&mut self) -> &mut R {
        &mut self.inner
    }

    /// Bytes received but not yet consumed.
    fn buffered(&self) -> usize {
        self.buf.len()
    }

    /// Reads one chunk into the buffer; `Ok(0)` at end of stream.
    fn fill(&mut self) -> Result<usize, HttpError> {
        let mut chunk = [0u8; 16 * 1024];
        loop {
            match self.inner.read(&mut chunk) {
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(HttpError::Timeout);
                }
                Err(_) => return Err(HttpError::Io),
            }
        }
    }

    /// Reads the next request's line and header fields. `Ok(None)` means the stream
    /// ended cleanly before a new request began.
    fn read_head(&mut self) -> Result<Option<RequestHead>, HttpError> {
        let mut scanned = 0usize;
        loop {
            // RFC 9112 section 2.2: ignore empty lines before a request line.
            while self.buf.starts_with(b"\r\n") {
                self.buf.drain(..2);
                scanned = 0;
            }
            if let Some(end) = find_header_end(&self.buf, scanned) {
                if end > MAX_HEADER_BYTES {
                    return Err(HttpError::HeaderTooLarge);
                }
                let head: Vec<u8> = self.buf.drain(..end).collect();
                return parse_request_head(&head).map(Some);
            }
            if self.buf.len() >= MAX_HEADER_BYTES {
                return Err(HttpError::HeaderTooLarge);
            }
            // The terminator may straddle the boundary with the next chunk.
            scanned = self.buf.len().saturating_sub(3);
            if self.fill()? == 0 {
                return if self.buf.is_empty() {
                    Ok(None)
                } else {
                    Err(HttpError::BadRequest(
                        "connection closed inside the request header",
                    ))
                };
            }
        }
    }

    /// Reads a body of exactly `len` bytes (already checked against the cap).
    fn read_body(&mut self, len: usize) -> Result<Vec<u8>, HttpError> {
        while self.buf.len() < len {
            if self.fill()? == 0 {
                return Err(HttpError::BadRequest(
                    "connection closed inside the request body",
                ));
            }
        }
        let rest = self.buf.split_off(len);
        Ok(std::mem::replace(&mut self.buf, rest))
    }
}

/// Position just past the first `\r\n\r\n` at or after `from`.
fn find_header_end(buf: &[u8], from: usize) -> Option<usize> {
    let from = from.min(buf.len());
    buf[from..]
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|p| from + p + 4)
}

fn is_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// Parses a request line and header section (ending in `\r\n\r\n`) and decides how
/// the body is framed: only `Content-Length` is supported, up to [`MAX_BODY_BYTES`].
fn parse_request_head(raw: &[u8]) -> Result<RequestHead, HttpError> {
    let text = String::from_utf8_lossy(raw);
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(HttpError::BadRequest("malformed request line"));
    };
    if method.is_empty() || !method.bytes().all(is_token_byte) {
        return Err(HttpError::BadRequest("malformed request method"));
    }
    match version {
        "HTTP/1.1" | "HTTP/1.0" => {}
        v if v.len() == 8
            && v.starts_with("HTTP/")
            && v.as_bytes()[5].is_ascii_digit()
            && v.as_bytes()[6] == b'.'
            && v.as_bytes()[7].is_ascii_digit() =>
        {
            return Err(HttpError::VersionNotSupported);
        }
        _ => return Err(HttpError::BadRequest("malformed HTTP version")),
    }
    let http11 = version == "HTTP/1.1";
    if target.bytes().any(|b| b.is_ascii_control()) {
        return Err(HttpError::BadRequest("control character in request target"));
    }
    let (path, query) = if target == "*" && method == "OPTIONS" {
        ("*", "")
    } else if target.starts_with('/') {
        target.split_once('?').unwrap_or((target, ""))
    } else {
        return Err(HttpError::BadRequest(
            "request target must be a path starting with /",
        ));
    };

    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            return Err(HttpError::BadRequest("obsolete line folding in header"));
        }
        let Some((name, value)) = line.split_once(':') else {
            return Err(HttpError::BadRequest("malformed header line"));
        };
        if name.is_empty() || !name.bytes().all(is_token_byte) {
            return Err(HttpError::BadRequest("malformed header name"));
        }
        let value = value.trim_matches([' ', '\t']);
        if value.bytes().any(|b| b.is_ascii_control() && b != b'\t') {
            return Err(HttpError::BadRequest("control character in header value"));
        }
        headers.push((name.to_ascii_lowercase(), value.to_string()));
    }

    let values = |name: &'static str| {
        headers
            .iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let hosts = values("host").count();
    if hosts > 1 || (http11 && hosts == 0) {
        return Err(HttpError::BadRequest("exactly one Host header is required"));
    }
    if values("origin").count() > 1 {
        return Err(HttpError::BadRequest("repeated Origin header"));
    }
    if values("transfer-encoding").next().is_some() {
        if values("content-length").next().is_some() {
            return Err(HttpError::BadRequest(
                "both Transfer-Encoding and Content-Length",
            ));
        }
        return Err(HttpError::NotImplemented(
            "Transfer-Encoding (such as chunked) is not supported; send Content-Length",
        ));
    }
    let mut content_length: Option<usize> = None;
    for value in values("content-length") {
        // A list of identical values is allowed (RFC 9110 section 8.6).
        for item in value.split(',') {
            let item = item.trim_matches([' ', '\t']);
            if item.is_empty() || !item.bytes().all(|b| b.is_ascii_digit()) {
                return Err(HttpError::BadRequest("invalid Content-Length"));
            }
            // A number too long to parse is simply too large.
            let n = item.parse::<usize>().unwrap_or(usize::MAX);
            if content_length.is_some_and(|prev| prev != n) {
                return Err(HttpError::BadRequest("conflicting Content-Length values"));
            }
            content_length = Some(n);
        }
    }
    let content_length = match content_length {
        Some(n) if n > MAX_BODY_BYTES => return Err(HttpError::PayloadTooLarge),
        Some(n) => n,
        None if matches!(method, "POST" | "PUT" | "PATCH") => {
            return Err(HttpError::LengthRequired)
        }
        None => 0,
    };
    let connection_has = |token: &str| {
        values("connection")
            .flat_map(|v| v.split(','))
            .any(|t| t.trim().eq_ignore_ascii_case(token))
    };
    let keep_alive = if http11 {
        !connection_has("close")
    } else {
        connection_has("keep-alive") && !connection_has("close")
    };
    let expect_continue = match values("expect").next() {
        None => false,
        Some(v) if v.eq_ignore_ascii_case("100-continue") => true,
        Some(_) => return Err(HttpError::ExpectationFailed),
    };

    Ok(RequestHead {
        method: method.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        headers,
        content_length,
        keep_alive,
        expect_continue,
    })
}

/// Reads from a socket against an absolute deadline rather than a per-read timeout,
/// so a client that trickles bytes cannot hold a connection open indefinitely.
struct DeadlineReader<'a> {
    stream: &'a TcpStream,
    deadline: Instant,
}

impl Read for DeadlineReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(remaining))?;
        let mut stream = self.stream;
        stream.read(buf)
    }
}

// ---------------------------------------------------------------------------
// Responses
// ---------------------------------------------------------------------------

enum Body {
    Empty,
    Static(&'static [u8]),
    Owned(Vec<u8>),
    Shared(Arc<[u8]>),
}

impl Body {
    fn as_slice(&self) -> &[u8] {
        match self {
            Body::Empty => &[],
            Body::Static(bytes) => bytes,
            Body::Owned(bytes) => bytes,
            Body::Shared(bytes) => bytes,
        }
    }
}

struct Response {
    status: &'static str,
    content_type: &'static str,
    body: Body,
    allow: Option<&'static str>,
    /// Close the connection after this response.
    close: bool,
}

impl Response {
    fn ok(content_type: &'static str, body: Body) -> Self {
        Self {
            status: "200 OK",
            content_type,
            body,
            allow: None,
            close: false,
        }
    }

    fn text(status: &'static str, message: &str) -> Self {
        Self {
            status,
            ..Self::ok(
                "text/plain; charset=utf-8",
                Body::Owned(message.as_bytes().to_vec()),
            )
        }
    }

    fn json(json: String) -> Self {
        Self::ok("application/json", Body::Owned(json.into_bytes()))
    }

    fn no_content() -> Self {
        Self {
            status: "204 No Content",
            ..Self::ok("", Body::Empty)
        }
    }

    fn with_allow(mut self, allow: &'static str) -> Self {
        self.allow = Some(allow);
        self
    }

    fn closing(mut self) -> Self {
        self.close = true;
        self
    }
}

/// The status line and headers of `resp`. No CORS headers: only the server's own
/// pages may read its responses. For HEAD the same head is sent without the body,
/// so Content-Length is the length a GET would have returned.
fn response_head(resp: &Response, keep_alive: bool) -> String {
    let mut head = format!("HTTP/1.1 {}\r\n", resp.status);
    if !resp.status.starts_with("204") {
        head.push_str(&format!(
            "Content-Type: {}\r\nContent-Length: {}\r\n",
            resp.content_type,
            resp.body.as_slice().len()
        ));
    }
    if let Some(allow) = resp.allow {
        head.push_str(&format!("Allow: {allow}\r\n"));
    }
    head.push_str("Cache-Control: no-store\r\n");
    head.push_str("X-Content-Type-Options: nosniff\r\n");
    head.push_str("Cross-Origin-Resource-Policy: same-origin\r\n");
    head.push_str(if keep_alive {
        "Connection: keep-alive\r\n\r\n"
    } else {
        "Connection: close\r\n\r\n"
    });
    head
}

fn send_response(
    stream: &TcpStream,
    resp: &Response,
    head_only: bool,
    keep_alive: bool,
    timeout: Duration,
) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    write_all_by(stream, response_head(resp, keep_alive).as_bytes(), deadline)?;
    if !head_only {
        write_all_by(stream, resp.body.as_slice(), deadline)?;
    }
    Ok(())
}

/// `write_all` that gives up at `deadline`, so a client that stops reading cannot
/// hold the connection's thread.
fn write_all_by(stream: &TcpStream, mut data: &[u8], deadline: Instant) -> io::Result<()> {
    let mut writer = stream;
    while !data.is_empty() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        stream.set_write_timeout(Some(remaining))?;
        match writer.write(data) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A stream that hands out the given chunks one `read` at a time, then an error
    /// of kind `end` (or end of stream when `None`).
    struct Chunks {
        chunks: VecDeque<Vec<u8>>,
        end: Option<io::ErrorKind>,
    }

    impl Read for Chunks {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let Some(chunk) = self.chunks.front_mut() else {
                return match self.end {
                    Some(kind) => Err(kind.into()),
                    None => Ok(0),
                };
            };
            let n = chunk.len().min(buf.len());
            buf[..n].copy_from_slice(&chunk[..n]);
            chunk.drain(..n);
            if chunk.is_empty() {
                self.chunks.pop_front();
            }
            Ok(n)
        }
    }

    fn reader(chunks: &[&[u8]]) -> RequestReader<Chunks> {
        RequestReader::new(Chunks {
            chunks: chunks.iter().map(|c| c.to_vec()).collect(),
            end: None,
        })
    }

    fn parse(raw: &str) -> Result<RequestHead, HttpError> {
        parse_request_head(raw.as_bytes())
    }

    fn status_of(result: Result<RequestHead, HttpError>) -> &'static str {
        match result {
            Ok(_) => "ok",
            Err(err) => err.status(),
        }
    }

    const HOST: &str = "Host: 127.0.0.1:8420\r\n";

    #[test]
    fn header_split_across_reads_is_assembled() {
        let mut r = reader(&[
            b"GET /api/pdf HT",
            b"TP/1.1\r\nHost: 127.0.0.1:8420\r",
            b"\n\r",
            b"\n",
        ]);
        let head = r.read_head().unwrap().unwrap();
        assert_eq!(head.method, "GET");
        assert_eq!(head.path, "/api/pdf");
        assert_eq!(head.header("host"), Some("127.0.0.1:8420"));
        assert_eq!(head.content_length, 0);
        assert!(head.keep_alive);
        assert!(r.read_head().unwrap().is_none());
    }

    #[test]
    fn request_trickled_one_byte_at_a_time_is_read() {
        let raw =
            format!("POST /api/compile?cold=1 HTTP/1.1\r\n{HOST}Content-Length: 5\r\n\r\nhello");
        let bytes: Vec<&[u8]> = raw.as_bytes().chunks(1).collect();
        let mut r = reader(&bytes);
        let head = r.read_head().unwrap().unwrap();
        assert_eq!(head.path, "/api/compile");
        assert_eq!(head.query, "cold=1");
        assert_eq!(r.read_body(head.content_length).unwrap(), b"hello");
        assert!(r.read_head().unwrap().is_none());
    }

    #[test]
    fn pipelined_requests_are_all_read() {
        let raw = format!(
            "\r\nGET /a HTTP/1.1\r\n{HOST}\r\n\
             POST /api/compile HTTP/1.1\r\n{HOST}Content-Length: 3\r\n\r\nabc\
             GET /b HTTP/1.1\r\n{HOST}\r\n"
        );
        let mut r = reader(&[raw.as_bytes()]);
        let first = r.read_head().unwrap().unwrap();
        assert_eq!(first.path, "/a");
        assert!(r.read_body(first.content_length).unwrap().is_empty());
        let second = r.read_head().unwrap().unwrap();
        assert_eq!(second.method, "POST");
        assert_eq!(r.read_body(second.content_length).unwrap(), b"abc");
        let third = r.read_head().unwrap().unwrap();
        assert_eq!(third.path, "/b");
        assert!(r.read_head().unwrap().is_none());
    }

    #[test]
    fn oversized_header_is_refused() {
        let big = format!(
            "GET / HTTP/1.1\r\n{HOST}X-Big: {}\r\n\r\n",
            "a".repeat(70 * 1024)
        );
        // Terminator not in sight before the cap ...
        let mut r = reader(&[&big.as_bytes()[..68 * 1024]]);
        assert!(matches!(r.read_head(), Err(HttpError::HeaderTooLarge)));
        // ... or arriving beyond it.
        let err = reader(&[big.as_bytes()]).read_head().unwrap_err();
        assert_eq!(err.status(), "431 Request Header Fields Too Large");
        // Just under the cap is fine.
        let fits = format!(
            "GET / HTTP/1.1\r\n{HOST}X-Big: {}\r\n\r\n",
            "a".repeat(60 * 1024)
        );
        assert!(reader(&[fits.as_bytes()]).read_head().unwrap().is_some());
    }

    #[test]
    fn chunked_bodies_are_refused() {
        let chunked = format!(
            "POST /api/compile HTTP/1.1\r\n{HOST}Transfer-Encoding: chunked\r\n\r\n\
             5\r\nhello\r\n0\r\n\r\n"
        );
        let err = reader(&[chunked.as_bytes()]).read_head().unwrap_err();
        assert_eq!(err.status(), "501 Not Implemented");
        let both = format!(
            "POST /api/compile HTTP/1.1\r\n{HOST}Transfer-Encoding: chunked\r\n\
             Content-Length: 5\r\n\r\n"
        );
        assert_eq!(status_of(parse(&both)), "400 Bad Request");
    }

    #[test]
    fn body_length_rules() {
        let post = |extra: &str| parse(&format!("POST /api/compile HTTP/1.1\r\n{HOST}{extra}\r\n"));
        assert_eq!(status_of(post("")), "411 Length Required");
        let too_big = "Content-Length: 16777217\r\n";
        assert_eq!(status_of(post(too_big)), "413 Content Too Large");
        let huge = "Content-Length: 99999999999999999999999999\r\n";
        assert_eq!(status_of(post(huge)), "413 Content Too Large");
        assert_eq!(
            status_of(post("Content-Length: abc\r\n")),
            "400 Bad Request"
        );
        assert_eq!(status_of(post("Content-Length: -1\r\n")), "400 Bad Request");
        let conflicting = "Content-Length: 5\r\nContent-Length: 6\r\n";
        assert_eq!(status_of(post(conflicting)), "400 Bad Request");
        assert_eq!(post("Content-Length: 5, 5\r\n").unwrap().content_length, 5);
        let at_cap = post("Content-Length: 16777216\r\n").unwrap();
        assert_eq!(at_cap.content_length, MAX_BODY_BYTES);
        // GET needs no length.
        let get = parse(&format!("GET /api/pdf HTTP/1.1\r\n{HOST}\r\n")).unwrap();
        assert_eq!(get.content_length, 0);
        // A body cut short is an error, not a shorter document.
        let short = format!("POST /api/compile HTTP/1.1\r\n{HOST}Content-Length: 10\r\n\r\nabc");
        let mut r = reader(&[short.as_bytes()]);
        let head = r.read_head().unwrap().unwrap();
        let body = r.read_body(head.content_length);
        assert!(matches!(body, Err(HttpError::BadRequest(_))));
    }

    #[test]
    fn malformed_requests_are_refused() {
        let bad = |raw: &str| status_of(parse(raw));
        let bad_request = "400 Bad Request";
        assert_eq!(bad("GARBAGE\r\n\r\n"), bad_request);
        assert_eq!(bad("GET  / HTTP/1.1\r\n\r\n"), bad_request);
        let http2 = format!("GET / HTTP/2.0\r\n{HOST}\r\n");
        assert_eq!(bad(&http2), "505 HTTP Version Not Supported");
        assert_eq!(bad(&format!("GET / HTTPS/1.1\r\n{HOST}\r\n")), bad_request);
        let absolute = format!("GET http://evil.example/ HTTP/1.1\r\n{HOST}\r\n");
        assert_eq!(bad(&absolute), bad_request);
        assert_eq!(
            bad("GET / HTTP/1.1\r\nHost : 127.0.0.1:8420\r\n\r\n"),
            bad_request
        );
        let folded = format!("GET / HTTP/1.1\r\n{HOST}X-A: 1\r\n folded\r\n\r\n");
        assert_eq!(bad(&folded), bad_request);
        let bare_lf = format!("GET / HTTP/1.1\r\n{HOST}X-A: a\nb\r\n\r\n");
        assert_eq!(bad(&bare_lf), bad_request);
        assert_eq!(bad("GET / HTTP/1.1\r\n\r\n"), bad_request);
        assert_eq!(
            bad(&format!("GET / HTTP/1.1\r\n{HOST}{HOST}\r\n")),
            bad_request
        );
        let origins = format!("GET / HTTP/1.1\r\n{HOST}Origin: a\r\nOrigin: b\r\n\r\n");
        assert_eq!(bad(&origins), bad_request);
        assert_eq!(bad(&format!("GET * HTTP/1.1\r\n{HOST}\r\n")), bad_request);
        let options = parse(&format!("OPTIONS * HTTP/1.1\r\n{HOST}\r\n")).unwrap();
        assert_eq!(options.path, "*");
        // End of stream inside a header.
        let mut r = reader(&[b"GET / HTTP/1.1\r\nHost: 127"]);
        assert!(matches!(r.read_head(), Err(HttpError::BadRequest(_))));
    }

    #[test]
    fn stalled_client_times_out() {
        let mut r = RequestReader::new(Chunks {
            chunks: VecDeque::from([b"GET / HTTP/1.1\r\n".to_vec()]),
            end: Some(io::ErrorKind::WouldBlock),
        });
        let err = r.read_head().unwrap_err();
        assert_eq!(err.status(), "408 Request Timeout");
        assert!(r.buffered() > 0);
    }

    #[test]
    fn connection_and_expect_headers() {
        let head = |raw: &str| parse(raw).unwrap();
        assert!(!head("GET / HTTP/1.0\r\n\r\n").keep_alive);
        assert!(head("GET / HTTP/1.0\r\nConnection: keep-alive\r\n\r\n").keep_alive);
        let close = format!("GET / HTTP/1.1\r\n{HOST}Connection: Close\r\n\r\n");
        assert!(!head(&close).keep_alive);
        assert!(head(&format!("GET / HTTP/1.1\r\n{HOST}\r\n")).keep_alive);
        let expect = head(&format!(
            "POST /api/compile HTTP/1.1\r\n{HOST}Content-Length: 2\r\n\
             Expect: 100-continue\r\n\r\n"
        ));
        assert!(expect.expect_continue);
        let teapot = format!("GET / HTTP/1.1\r\n{HOST}Expect: teapot\r\n\r\n");
        assert_eq!(status_of(parse(&teapot)), "417 Expectation Failed");
    }

    #[test]
    fn methods_are_dispatched() {
        assert_eq!(dispatch("GET", "/"), Dispatch::Handle);
        assert_eq!(dispatch("HEAD", "/api/pdf"), Dispatch::Handle);
        assert_eq!(dispatch("HEAD", "/vfs/figs/plot.png"), Dispatch::Handle);
        assert_eq!(dispatch("POST", "/api/compile"), Dispatch::Handle);
        assert_eq!(
            dispatch("OPTIONS", "/api/compile"),
            Dispatch::Options(ACTION)
        );
        assert_eq!(
            dispatch("OPTIONS", "/api/pdf"),
            Dispatch::Options(READ_ONLY)
        );
        assert!(matches!(dispatch("OPTIONS", "*"), Dispatch::Options(_)));
        // The state-changing endpoints no longer answer GET.
        assert_eq!(
            dispatch("GET", "/api/init"),
            Dispatch::MethodNotAllowed(ACTION)
        );
        assert_eq!(
            dispatch("GET", "/api/template"),
            Dispatch::MethodNotAllowed(ACTION)
        );
        assert_eq!(
            dispatch("HEAD", "/api/compile"),
            Dispatch::MethodNotAllowed(ACTION)
        );
        assert_eq!(
            dispatch("POST", "/api/pdf"),
            Dispatch::MethodNotAllowed(READ_ONLY)
        );
        assert_eq!(
            dispatch("DELETE", "/"),
            Dispatch::MethodNotAllowed(READ_ONLY)
        );
        assert_eq!(dispatch("BREW", "/"), Dispatch::NotImplemented);
        assert_eq!(dispatch("GET", "/etc/passwd"), Dispatch::NotFound);
    }

    #[test]
    fn response_heads() {
        let resp = Response::ok("text/plain", Body::Owned(b"hello".to_vec()));
        let head = response_head(&resp, true);
        assert!(head.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(head.contains("Content-Length: 5\r\n"));
        assert!(head.contains("Connection: keep-alive\r\n"));
        assert!(head.contains("X-Content-Type-Options: nosniff\r\n"));
        assert!(head.ends_with("\r\n\r\n"));
        assert!(!head
            .to_ascii_lowercase()
            .contains("access-control-allow-origin"));
        assert!(response_head(&resp.closing(), false).contains("Connection: close\r\n"));

        let options = response_head(&Response::no_content().with_allow(ACTION), true);
        assert!(options.starts_with("HTTP/1.1 204 No Content\r\n"));
        assert!(options.contains("Allow: POST, OPTIONS\r\n"));
        assert!(!options.contains("Content-Length"));
    }

    fn request(method: &str, headers: &[(&str, &str)]) -> RequestHead {
        let mut raw = format!("{method} /api/compile HTTP/1.1\r\n");
        for (k, v) in headers {
            raw.push_str(&format!("{k}: {v}\r\n"));
        }
        if method == "POST" {
            raw.push_str("Content-Length: 0\r\n");
        }
        raw.push_str("\r\n");
        parse(&raw).unwrap()
    }

    #[test]
    fn host_header_must_name_this_server() {
        let check = |host: &str| check_request_origin(&request("GET", &[("Host", host)]), 8420);
        assert!(check("127.0.0.1:8420").is_ok());
        assert!(check("localhost:8420").is_ok());
        assert!(check("LocalHost:8420").is_ok());
        // DNS rebinding: an attacker's name that resolves to 127.0.0.1.
        assert!(check("attacker.example:8420").is_err());
        assert!(check("127.0.0.1.nip.io:8420").is_err());
        assert!(check("127.0.0.1:9999").is_err());
        assert!(check("127.0.0.1").is_err());
        assert!(check("localhost").is_err());
        let http10 = parse("GET / HTTP/1.0\r\n\r\n").unwrap();
        assert!(check_request_origin(&http10, 8420).is_err());
        assert!(host_allowed("localhost", 80));
    }

    #[test]
    fn origin_must_be_this_server() {
        let check = |origin: &str| {
            let req = request("POST", &[("Host", "127.0.0.1:8420"), ("Origin", origin)]);
            check_request_origin(&req, 8420)
        };
        assert!(check("http://127.0.0.1:8420").is_ok());
        assert!(check("http://localhost:8420").is_ok());
        assert!(check("https://evil.example").is_err());
        assert!(check("null").is_err());
        assert!(check("http://127.0.0.1:9999").is_err());
        assert!(check("https://127.0.0.1:8420").is_err());
        assert!(check("http://127.0.0.1:8420.evil.example").is_err());
        // No Origin at all (curl, the VS Code extension) is fine.
        let plain = request("POST", &[("Host", "localhost:8420")]);
        assert!(check_request_origin(&plain, 8420).is_ok());
    }

    #[test]
    fn cross_site_subresource_requests_are_refused() {
        let check = |method: &str, site: &str, mode: &str, dest: &str| {
            let req = request(
                method,
                &[
                    ("Host", "127.0.0.1:8420"),
                    ("Sec-Fetch-Site", site),
                    ("Sec-Fetch-Mode", mode),
                    ("Sec-Fetch-Dest", dest),
                ],
            );
            check_request_origin(&req, 8420).is_ok()
        };
        assert!(check("GET", "same-origin", "cors", "empty"));
        assert!(check("POST", "same-origin", "cors", "empty"));
        assert!(check("GET", "none", "navigate", "document"));
        // Following a link to the studio from elsewhere.
        assert!(check("GET", "cross-site", "navigate", "document"));
        // <img>, <script>, <iframe> and fetch() from another site or port.
        assert!(!check("GET", "cross-site", "no-cors", "image"));
        assert!(!check("GET", "cross-site", "no-cors", "script"));
        assert!(!check("GET", "cross-site", "navigate", "iframe"));
        assert!(!check("GET", "same-site", "cors", "empty"));
        assert!(!check("POST", "cross-site", "navigate", "document"));
    }

    #[test]
    fn connection_slots_are_capped() {
        let active = Arc::new(AtomicUsize::new(0));
        let a = ConnectionSlot::acquire(&active, 2).unwrap();
        let _b = ConnectionSlot::acquire(&active, 2).unwrap();
        assert!(ConnectionSlot::acquire(&active, 2).is_none());
        drop(a);
        assert!(ConnectionSlot::acquire(&active, 2).is_some());
        assert_eq!(active.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn state_poisoned_by_a_panicking_handler_is_recovered() {
        let vfs = NativeVfs::new_confined(".");
        let examples_vfs = NativeVfs::new_confined("examples");
        let engine = IncrementalEngine::new(&vfs);
        let studio = Studio {
            state: Mutex::new(SharedStudioState {
                vfs,
                examples_vfs,
                engine,
                initial_source: String::new(),
                source: String::new(),
                filename: String::from("manuscript.tex"),
                cached_bundle: None,
            }),
            port: 8420,
        };
        let crashed = std::thread::scope(|s| {
            s.spawn(|| {
                let _guard = studio.state.lock().unwrap();
                panic!("simulated panic inside a handler (expected in this test)");
            })
            .join()
        });
        assert!(crashed.is_err());
        assert!(studio.state.is_poisoned());
        let st = lock_state(&studio);
        assert!(st.engine.pages().is_empty());
        drop(st);
        assert!(!studio.state.is_poisoned());
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(
            percent_decode(".%2F/etc/hostname", false),
            ".//etc/hostname"
        );
        assert_eq!(percent_decode("%2e%2e/x", false), "../x");
        assert_eq!(percent_decode("c++.tex", false), "c++.tex");
        assert_eq!(percent_decode("a+b%20c", true), "a b c");
        assert_eq!(percent_decode("100%", false), "100%");
        assert_eq!(percent_decode("%zz%4", false), "%zz%4");
    }
}
