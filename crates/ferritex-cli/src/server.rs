use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ferritex_layout::IncrementalEngine;
use ferritex_pdf::write_pdf_with_fonts;
use ferritex_render::{
    push_json_escaped, serialize_live_delta_json_with_vfs, synctex_forward_json,
    synctex_inverse_json, write_synctex,
};
use ferritex_vfs::native::NativeVfs;

const EMBEDDED_STUDIO_HTML: &str = include_str!("../../../web/index.html");
const EMBEDDED_WORKER_JS: &str = include_str!("../../../web/worker.js");

struct SharedStudioState {
    vfs: NativeVfs,
    examples_vfs: NativeVfs,
    engine: IncrementalEngine,
    initial_source: String,
    source: String,
    filename: String,
    cached_bundle: Option<Arc<[u8]>>,
}

pub fn run_live_server(
    initial_source: String,
    root_dir: &Path,
    port: u16,
) -> std::io::Result<()> {
    let vfs = NativeVfs::new(root_dir);
    let examples_vfs = NativeVfs::new("examples");
    let mut engine = IncrementalEngine::new(&vfs);
    let cold_upd = engine.compile_cold(initial_source.as_bytes(), &vfs);
    println!(
        "Ferritex Pure-WASM + Native Live Studio ready on http://127.0.0.1:{port}\n  Loaded {} real TeX Live .tfm fonts | Initial cold compile: {} pages in {:.2} ms",
        engine.fonts.loaded_real_tfms,
        cold_upd.stats.total_pages,
        cold_upd.stats.timings.total_compile_us as f64 / 1000.0
    );

    let shared = Arc::new(Mutex::new(SharedStudioState {
        vfs,
        examples_vfs,
        engine,
        initial_source: initial_source.clone(),
        source: initial_source,
        filename: String::from("manuscript.tex"),
        cached_bundle: None,
    }));

    let listener = TcpListener::bind(("127.0.0.1", port))?;
    for stream in listener.incoming().flatten() {
        let state = Arc::clone(&shared);
        std::thread::spawn(move || {
            let _ = handle_connection(stream, &state);
        });
    }
    Ok(())
}

fn handle_connection(
    mut stream: TcpStream,
    state: &Mutex<SharedStudioState>,
) -> std::io::Result<()> {
    let _ = stream.set_nodelay(true);
    let mut buf = vec![0u8; 65536];
    loop {
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        let Some(hdr_end) = find_header_end(&buf[..n]) else {
            return Ok(());
        };
        let hdr_str = String::from_utf8_lossy(&buf[..hdr_end]).to_string();
        let mut lines = hdr_str.lines();
        let req_line = lines.next().unwrap_or("");
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("GET");
        let raw_target = parts.next().unwrap_or("/");
        let (path, query) = raw_target
            .split_once('?')
            .map(|(p, q)| (p, q))
            .unwrap_or((raw_target, ""));

        let mut content_len = 0usize;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                if k.eq_ignore_ascii_case("content-length") {
                    content_len = v.trim().parse::<usize>().unwrap_or(0);
                }
            }
        }

        let mut body = buf[hdr_end..n].to_vec();
        while body.len() < content_len {
            let mut chunk = vec![0u8; (content_len - body.len()).min(65536)];
            let r = stream.read(&mut chunk)?;
            if r == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..r]);
        }

        match (method, path) {
            ("GET", "/") | ("GET", "/index.html") => {
                if let Ok(disk_html) = std::fs::read("web/index.html") {
                    write_http_response(
                        &mut stream,
                        "200 OK",
                        "text/html; charset=utf-8",
                        &disk_html,
                    )?;
                } else {
                    write_http_response(
                        &mut stream,
                        "200 OK",
                        "text/html; charset=utf-8",
                        EMBEDDED_STUDIO_HTML.as_bytes(),
                    )?;
                }
            }
            ("GET", "/worker.js") => {
                if let Ok(disk_js) = std::fs::read("web/worker.js") {
                    write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/javascript; charset=utf-8",
                        &disk_js,
                    )?;
                } else {
                    write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/javascript; charset=utf-8",
                        EMBEDDED_WORKER_JS.as_bytes(),
                    )?;
                }
            }
            ("GET", "/ferritex_wasm.wasm") => {
                let wasm_cands = [
                    "web/ferritex_wasm.wasm",
                    "target/wasm32-unknown-unknown/release/ferritex_wasm.wasm",
                    "target/wasm32-unknown-unknown/debug/ferritex_wasm.wasm",
                ];
                let mut found_wasm = None;
                for cand in wasm_cands {
                    if let Ok(bytes) = std::fs::read(cand) {
                        found_wasm = Some(bytes);
                        break;
                    }
                }
                if let Some(wasm_bytes) = found_wasm {
                    write_http_response(&mut stream, "200 OK", "application/wasm", &wasm_bytes)?;
                } else {
                    write_http_response(
                        &mut stream,
                        "404 Not Found",
                        "text/plain",
                        b"ferritex_wasm.wasm not built yet",
                    )?;
                }
            }
            ("GET", "/texlive-core.ftxbundle") => {
                if let Ok(disk_bundle) = std::fs::read("web/texlive-core.ftxbundle") {
                    write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/octet-stream",
                        &disk_bundle,
                    )?;
                } else {
                    let bundle_arc = {
                        let mut guard = state.lock().unwrap();
                        if let Some(ref existing) = guard.cached_bundle {
                            Arc::clone(existing)
                        } else {
                            let (bundle, _, _, _) =
                                crate::build_core_texlive_bundle(&guard.vfs, true);
                            let arc: Arc<[u8]> = Arc::from(bundle.to_bytes().into_boxed_slice());
                            guard.cached_bundle = Some(Arc::clone(&arc));
                            arc
                        }
                    };
                    write_http_response(
                        &mut stream,
                        "200 OK",
                        "application/octet-stream",
                        &bundle_arc,
                    )?;
                }
            }
            ("GET", p) if p.starts_with("/vfs/") => {
                let asset_rel = percent_decode(&p["/vfs/".len()..]);
                let resolved = {
                    let guard = state.lock().unwrap();
                    guard
                        .vfs
                        .resolve_asset_for_http(&asset_rel)
                        .or_else(|| guard.examples_vfs.resolve_asset_for_http(&asset_rel))
                };
                if let Some((mime, bytes)) = resolved {
                    write_http_response(&mut stream, "200 OK", mime, &bytes)?;
                } else {
                    write_http_response(
                        &mut stream,
                        "404 Not Found",
                        "text/plain",
                        b"Asset Not Found",
                    )?;
                }
            }
            ("GET", "/api/template") => {
                let tpl_name = query_param(query, "name").unwrap_or_else(|| String::from("init"));
                let (fname, src) = {
                    let mut guard = state.lock().unwrap();
                    let loaded = match tpl_name.as_str() {
                        "quantum" => std::fs::read_to_string("examples/arxiv_quantum_algo.tex")
                            .ok()
                            .map(|s| (String::from("arxiv_quantum_algo.tex"), s)),
                        "ml" => std::fs::read_to_string("examples/arxiv_ml_twocol.tex")
                            .ok()
                            .map(|s| (String::from("arxiv_ml_twocol.tex"), s)),
                        "math" => std::fs::read_to_string("examples/arxiv_math_paper.tex")
                            .ok()
                            .map(|s| (String::from("arxiv_math_paper.tex"), s)),
                        "benchmark" => Some((
                            String::from("arxiv_benchmark.tex"),
                            crate::paper_gen::generate_arxiv_benchmark_paper(16, "2.0mm"),
                        )),
                        _ => Some((
                            String::from("manuscript.tex"),
                            guard.initial_source.clone(),
                        )),
                    };
                    let pair = loaded.unwrap_or_else(|| {
                        (
                            String::from("manuscript.tex"),
                            guard.initial_source.clone(),
                        )
                    });
                    guard.filename = pair.0.clone();
                    guard.source = pair.1.clone();
                    pair
                };
                let mut resp = String::with_capacity(src.len() + 96);
                resp.push_str(r#"{"filename":""#);
                push_json_escaped(&mut resp, &fname);
                resp.push_str(r#"","source":""#);
                push_json_escaped(&mut resp, &src);
                resp.push_str(r#""}"#);
                write_http_response(&mut stream, "200 OK", "application/json", resp.as_bytes())?;
            }
            ("GET", "/api/init") => {
                let mut guard = state.lock().unwrap();
                let src_clone = guard.source.clone();
                let fname = guard.filename.clone();
                let vfs_ptr = &guard.vfs as *const NativeVfs;
                // SAFETY: `vfs` lives inside `guard` and is read-only during `compile_cold`
                let upd = guard
                    .engine
                    .compile_cold(src_clone.as_bytes(), unsafe { &*vfs_ptr });
                let mut render_us = 0u64;
                let delta_json = serialize_live_delta_json_with_vfs(
                    &upd,
                    guard.engine.pages(),
                    Some(unsafe { &*vfs_ptr }),
                    &mut render_us,
                );
                let mut resp = String::with_capacity(src_clone.len() + delta_json.len() + 96);
                resp.push_str(r#"{"filename":""#);
                push_json_escaped(&mut resp, &fname);
                resp.push_str(r#"","source":""#);
                push_json_escaped(&mut resp, &src_clone);
                resp.push_str(r#"","render_us":"#);
                resp.push_str(&render_us.to_string());
                resp.push_str(r#","payload":"#);
                resp.push_str(&delta_json);
                resp.push('}');
                write_http_response(&mut stream, "200 OK", "application/json", resp.as_bytes())?;
            }
            ("POST", "/api/compile") => {
                let t0 = Instant::now();
                let force_cold = query_param(query, "cold").as_deref() == Some("1");
                let new_src = String::from_utf8_lossy(&body).into_owned();
                let mut guard = state.lock().unwrap();
                guard.source = new_src;
                let src_bytes = guard.source.as_bytes().to_vec();
                let use_examples_vfs = guard.filename.starts_with("arxiv_")
                    && guard.examples_vfs.root_dir().is_dir();
                let active_vfs_ptr: *const NativeVfs = if use_examples_vfs {
                    &guard.examples_vfs as *const NativeVfs
                } else {
                    &guard.vfs as *const NativeVfs
                };
                let upd = if force_cold {
                    guard
                        .engine
                        .compile_cold(&src_bytes, unsafe { &*active_vfs_ptr })
                } else {
                    guard
                        .engine
                        .compile_incremental(&src_bytes, unsafe { &*active_vfs_ptr })
                };
                let mut render_us = 0u64;
                let delta_json = serialize_live_delta_json_with_vfs(
                    &upd,
                    guard.engine.pages(),
                    Some(unsafe { &*active_vfs_ptr }),
                    &mut render_us,
                );
                let e2e_us = t0.elapsed().as_micros() as u64;
                let wrapped =
                    format!(r#"{{"e2e_us":{e2e_us},"render_us":{render_us},"payload":{delta_json}}}"#);
                write_http_response(
                    &mut stream,
                    "200 OK",
                    "application/json",
                    wrapped.as_bytes(),
                )?;
            }
            ("GET", "/api/synctex/forward") => {
                let line = query_param(query, "line")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(1);
                let json = {
                    let guard = state.lock().unwrap();
                    synctex_forward_json(guard.engine.pages(), line)
                };
                write_http_response(&mut stream, "200 OK", "application/json", json.as_bytes())?;
            }
            ("GET", "/api/synctex/inverse") => {
                let page = query_param(query, "page")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                let x = query_param(query, "x")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let y = query_param(query, "y")
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let json = {
                    let guard = state.lock().unwrap();
                    synctex_inverse_json(guard.engine.pages(), page, x, y)
                };
                write_http_response(&mut stream, "200 OK", "application/json", json.as_bytes())?;
            }
            ("GET", "/api/synctex/file") => {
                let synctex_bytes = {
                    let guard = state.lock().unwrap();
                    write_synctex(&guard.filename, guard.engine.pages())
                };
                write_http_response(
                    &mut stream,
                    "200 OK",
                    "text/plain; charset=utf-8",
                    &synctex_bytes,
                )?;
            }
            ("GET", "/api/pdf") => {
                let pdf = {
                    let guard = state.lock().unwrap();
                    let active_vfs = if guard.filename.starts_with("arxiv_")
                        && guard.examples_vfs.root_dir().is_dir()
                    {
                        &guard.examples_vfs
                    } else {
                        &guard.vfs
                    };
                    write_pdf_with_fonts(
                        guard.engine.pages(),
                        Some(&guard.engine.fonts),
                        Some(active_vfs),
                    )
                };
                write_http_response(&mut stream, "200 OK", "application/pdf", &pdf)?;
            }
            _ => {
                write_http_response(&mut stream, "404 Not Found", "text/plain", b"Not Found")?;
            }
        }
    }
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn percent_decode(input: &str) -> String {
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
        } else if bytes[i] == b'+' {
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

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4)
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: keep-alive\r\nCache-Control: no-store\r\n\r\n",
        body.len()
    );
    stream.write_all(hdr.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}
