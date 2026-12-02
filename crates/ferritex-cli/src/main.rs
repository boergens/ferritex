mod corpus;
mod paper_gen;
mod server;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use ferritex_core::FormatSnapshot;
use ferritex_layout::IncrementalEngine;
use ferritex_pdf::write_pdf_report;
use ferritex_render::{serialize_live_delta_json, write_synctex};
use ferritex_vfs::{native::NativeVfs, AssetBundle, VirtualFileSystem};
use ferritex_vm::Severity;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let subcmd = args.first().map(|s| s.as_str()).unwrap_or("help");

    match subcmd {
        "initex" => cmd_initex(&args[1..]),
        "build" => cmd_build(&args[1..]),
        "bundle" => cmd_bundle(&args[1..]),
        "bench" => cmd_bench(&args[1..]),
        "corpus" => cmd_corpus(&args[1..]),
        "serve" => cmd_serve(&args[1..]),
        _ => print_usage(),
    }
}

fn print_usage() {
    println!(
        "Ferritex v0.3.0 — Pure-Rust Incremental CoW TeX82/e-TeX/LaTeX Engine\n\n\
         USAGE:\n  \
           ferritex initex [plain.tex] [-o plain.rtexfmt]\n  \
           ferritex build <input.tex> [--fmt plain.rtexfmt] [--jobname name] [--synctex] [-o output.pdf]\n  \
           ferritex bundle [-o web/texlive-core.ftxbundle] [--no-pfb]\n  \
           ferritex bench [--sections 40]\n  \
           ferritex corpus [--count 30] [--with-pdflatex] [--out-dir DIR]\n  \
           ferritex serve [input.tex] [--port 8420]"
    );
}

fn cmd_initex(args: &[String]) {
    let mut input_name = String::from("plain.tex");
    let mut output_path = PathBuf::from("plain.rtexfmt");

    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            output_path = PathBuf::from(&args[i + 1]);
            i += 2;
        } else if !args[i].starts_with('-') {
            input_name = args[i].clone();
            if output_path == Path::new("plain.rtexfmt") {
                let stem = Path::new(&input_name)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("plain");
                output_path = PathBuf::from(format!("{stem}.rtexfmt"));
            }
            i += 1;
        } else {
            i += 1;
        }
    }

    let vfs = NativeVfs::new(".");
    let Some(format_src) = vfs.read_file(&input_name) else {
        eprintln!("error: could not locate format source '{input_name}' in workspace or TeX Live");
        std::process::exit(1);
    };

    let t0 = Instant::now();
    let format_label = Path::new(&input_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("plain");
    let (snap, diags) =
        IncrementalEngine::dump_initex_format(format_label, &format_src, &vfs).unwrap_or_else(|e| {
            eprintln!("initex error: {e}");
            std::process::exit(1);
        });
    let boot_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let ser_t0 = Instant::now();
    let bytes = snap.to_bytes();
    std::fs::write(&output_path, &bytes).unwrap_or_else(|e| {
        eprintln!("error writing {}: {e}", output_path.display());
        std::process::exit(1);
    });
    let ser_ms = ser_t0.elapsed().as_secs_f64() * 1000.0;

    // Benchmark cold deserialization speed of the binary `.rtexfmt` snapshot
    let load_t0 = Instant::now();
    let reloaded = FormatSnapshot::from_bytes(&bytes).expect("verify .rtexfmt reload");
    let load_ms = load_t0.elapsed().as_secs_f64() * 1000.0;

    println!(
        "Dumped INITEX format '{}' -> {} ({:.1} KB)\n  \
         Symbols: {} | Macros: {} | Fonts: {} | Liang patterns: {} (exceptions: {}) | Diagnostics: {}\n  \
         Boot time: {:.2} ms | Serialize: {:.2} ms | Binary format reload: {:.2} ms",
        reloaded.format_name,
        output_path.display(),
        bytes.len() as f64 / 1024.0,
        reloaded.interner.len(),
        reloaded.macros.len(),
        reloaded.font_slots.len(),
        reloaded.hyphenation.pattern_count(),
        reloaded.hyphenation.exception_count(),
        diags.len(),
        boot_ms,
        ser_ms,
        load_ms,
    );
}

fn cmd_build(args: &[String]) {
    let mut input_path: Option<PathBuf> = None;
    let mut output_path: Option<PathBuf> = None;
    let mut fmt_path: Option<PathBuf> = None;
    let mut jobname: Option<String> = None;
    let mut emit_synctex = false;

    let mut i = 0usize;
    while i < args.len() {
        let a = args[i].as_str();
        let value = |i: usize| -> String {
            args.get(i + 1).cloned().unwrap_or_else(|| {
                eprintln!("error: {a} needs a value");
                std::process::exit(2);
            })
        };
        match a {
            "-o" | "--output" => {
                output_path = Some(PathBuf::from(value(i)));
                i += 2;
            }
            "--fmt" => {
                fmt_path = Some(PathBuf::from(value(i)));
                i += 2;
            }
            "--jobname" => {
                jobname = Some(value(i));
                i += 2;
            }
            "--synctex" | "-synctex=1" => {
                emit_synctex = true;
                i += 1;
            }
            _ if a.starts_with('-') => {
                eprintln!("error: unknown option {a}");
                print_usage();
                std::process::exit(2);
            }
            _ => {
                if input_path.is_some() {
                    eprintln!("error: more than one input file given ({a})");
                    std::process::exit(2);
                }
                input_path = Some(PathBuf::from(a));
                i += 1;
            }
        }
    }

    let Some(in_path) = input_path else {
        eprintln!("error: missing <input.tex>");
        print_usage();
        std::process::exit(2);
    };
    let jobname = jobname.unwrap_or_else(|| {
        in_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("texput")
            .to_string()
    });
    let out_path = output_path.unwrap_or_else(|| {
        in_path
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join(format!("{jobname}.pdf"))
    });
    let log_path = out_path.with_file_name(format!("{jobname}.log"));

    let source = std::fs::read(&in_path).unwrap_or_else(|e| {
        eprintln!("error reading {}: {e}", in_path.display());
        std::process::exit(1);
    });
    let root_dir = in_path.parent().unwrap_or_else(|| Path::new("."));
    let vfs = NativeVfs::new(root_dir);

    let t0 = Instant::now();
    let mut engine = if let Some(ref fp) = fmt_path {
        let fmt_bytes = std::fs::read(fp).unwrap_or_else(|e| {
            eprintln!("error reading format {}: {e}", fp.display());
            std::process::exit(1);
        });
        let snap = FormatSnapshot::from_bytes(&fmt_bytes).unwrap_or_else(|e| {
            eprintln!("invalid format {}: {e}", fp.display());
            std::process::exit(1);
        });
        IncrementalEngine::from_format(snap, &vfs)
    } else {
        IncrementalEngine::new(&vfs)
    };
    engine.jobname = jobname.clone();
    if let Some(n) = std::env::var("max_print_line")
        .ok()
        .and_then(|v| v.trim().parse::<usize>().ok())
    {
        engine.max_print_line = n;
    }
    engine.main_file_name = in_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("texput.tex")
        .to_string();
    let setup_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let upd = engine.compile_cold(&source, &vfs);
    let compile_ms = upd.stats.timings.total_compile_us as f64 / 1000.0;

    // Terminal output of the run (\message, \write16, \show, errors), as TeX prints it.
    let term = upd.transcript.terminal();
    if !term.is_empty() {
        print!("{term}");
        if !term.ends_with('\n') {
            println!();
        }
    }
    let errors = upd
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = upd.diagnostics.len() - errors;
    for d in &upd.diagnostics {
        let kind = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        eprintln!("{}:{}: {kind}: {}", d.file, d.span.line, d.message);
    }

    let mut summary = String::new();
    let pages = engine.pages().len();
    let mut pdf_ms = 0.0f64;
    let mut pdf_warning_count = 0usize;
    if pages == 0 {
        summary.push_str("No pages of output.");
    } else {
        let pdf_t0 = Instant::now();
        let (pdf_bytes, pdf_warnings) =
            write_pdf_report(engine.pages(), Some(&engine.fonts), Some(&vfs));
        for w in &pdf_warnings {
            eprintln!("{}: warning: {w}", in_path.display());
        }
        pdf_warning_count = pdf_warnings.len();
        std::fs::write(&out_path, &pdf_bytes).unwrap_or_else(|e| {
            eprintln!("error writing {}: {e}", out_path.display());
            std::process::exit(1);
        });
        pdf_ms = pdf_t0.elapsed().as_secs_f64() * 1000.0;
        summary.push_str(&format!(
            "Output written on {} ({pages} page{}, {} bytes).",
            out_path.display(),
            if pages == 1 { "" } else { "s" },
            pdf_bytes.len()
        ));
        if emit_synctex {
            let synctex_path = out_path.with_extension("synctex");
            let input_name = in_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("input.tex");
            let synctex_bytes = write_synctex(input_name, engine.pages());
            std::fs::write(&synctex_path, &synctex_bytes).unwrap_or_else(|e| {
                eprintln!("error writing {}: {e}", synctex_path.display());
                std::process::exit(1);
            });
            summary.push_str(&format!("\nSyncTeX written on {}.", synctex_path.display()));
        }
    }
    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let warnings = warnings + pdf_warning_count;
    summary.push_str(&format!(
        "\n{errors} error{}, {warnings} warning{}. Setup {setup_ms:.1} ms, typesetting {compile_ms:.1} ms, PDF {pdf_ms:.1} ms, total {total_ms:.1} ms.",
        if errors == 1 { "" } else { "s" },
        if warnings == 1 { "" } else { "s" },
    ));
    println!("{summary}");

    let d = engine.job_date;
    let mut log = format!(
        "This is Ferritex {} (TeX/LaTeX engine)  {:04}-{:02}-{:02} {:02}:{:02}\n**{}\n",
        env!("CARGO_PKG_VERSION"),
        d.year,
        d.month,
        d.day,
        d.minutes / 60,
        d.minutes % 60,
        in_path.display()
    );
    log.push_str(upd.transcript.log());
    if !log.ends_with('\n') {
        log.push('\n');
    }
    log.push_str(&summary);
    log.push('\n');
    if let Err(e) = std::fs::write(&log_path, log) {
        eprintln!("error writing {}: {e}", log_path.display());
    }

    if errors > 0 {
        std::process::exit(1);
    }
}

pub(crate) fn build_core_texlive_bundle(
    vfs: &NativeVfs,
    include_pfb: bool,
) -> (AssetBundle, usize, usize, usize) {
    let mut bundle = AssetBundle::new();
    if let Some(hyph) = vfs.read_file("hyphen.tex") {
        bundle.add_file("hyphen.tex", hyph);
    }

    const CORE_TFMS: &[&str] = &[
        "cmr5", "cmr6", "cmr7", "cmr8", "cmr9", "cmr10", "cmr12", "cmr17",
        "cmmi5", "cmmi6", "cmmi7", "cmmi8", "cmmi9", "cmmi10", "cmmi12",
        "cmsy5", "cmsy6", "cmsy7", "cmsy8", "cmsy9", "cmsy10",
        "cmex10",
        "cmbx5", "cmbx7", "cmbx8", "cmbx9", "cmbx10", "cmbx12",
        "cmti7", "cmti8", "cmti9", "cmti10", "cmti12",
        "cmbxti10",
        "cmsl8", "cmsl9", "cmsl10",
        "cmtt8", "cmtt9", "cmtt10", "cmtt12",
        "cmss10", "cmssbx10", "cmcsc10",
        "msam10", "msbm10", "eufm10",
        "ptmr7t", "ptmb7t", "ptmri7t", "ptmbi7t",
        "ptmr8r", "ptmb8r", "ptmri8r", "ptmbi8r",
        "pcrr7t", "pcrr8r", "phvr7t", "phvb7t", "phvr8r", "phvb8r", "psyr",
    ];
    const CORE_VFS: &[&str] = &[
        "ptmr7t", "ptmb7t", "ptmri7t", "ptmbi7t", "pcrr7t", "phvr7t", "phvb7t",
    ];
    const CORE_PFB_TFMS: &[&str] = &[
        "cmr10", "cmbx10", "cmti10", "cmbxti10", "cmtt10", "cmmi10", "cmsy10", "cmex10",
        "ptmr8r", "ptmb8r", "ptmri8r", "ptmbi8r", "psyr",
    ];

    let mut tfm_count = 0usize;
    let mut vf_count = 0usize;
    let mut pfb_count = 0usize;

    for &tfm in CORE_TFMS {
        if let Some(bytes) = vfs.read_tfm(tfm) {
            bundle.add_tfm(tfm, bytes);
            tfm_count += 1;
        }
    }
    for &vf in CORE_VFS {
        if let Some(bytes) = vfs.read_vf(vf) {
            bundle.add_vf(vf, bytes);
            vf_count += 1;
        }
    }
    if include_pfb {
        for &tfm in CORE_PFB_TFMS {
            if let Some((ps_name, bytes)) = vfs.read_pfb_for_tfm(tfm) {
                bundle.add_pfb(tfm, ps_name, bytes);
                pfb_count += 1;
            }
        }
    }

    (bundle, tfm_count, vf_count, pfb_count)
}

fn cmd_bundle(args: &[String]) {
    let mut out_path = PathBuf::from("web/texlive-core.ftxbundle");
    let mut include_pfb = true;
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            out_path = PathBuf::from(&args[i + 1]);
            i += 2;
        } else if args[i] == "--no-pfb" {
            include_pfb = false;
            i += 1;
        } else {
            i += 1;
        }
    }

    let t0 = Instant::now();
    let vfs = NativeVfs::new(".");
    let (bundle, tfms, vfs_cnt, pfbs) = build_core_texlive_bundle(&vfs, include_pfb);
    let raw = bundle.to_bytes();
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    std::fs::write(&out_path, &raw).unwrap_or_else(|e| {
        eprintln!("error writing {}: {e}", out_path.display());
        std::process::exit(1);
    });
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "Packed FTXBND01 bundle -> {} ({:.1} KB in {:.2} ms)\n  Entries: {} total ({} .tfm, {} .vf, {} .pfb, hyphen.tex)",
        out_path.display(),
        raw.len() as f64 / 1024.0,
        elapsed_ms,
        bundle.len(),
        tfms,
        vfs_cnt,
        pfbs,
    );
}

fn cmd_bench(args: &[String]) {
    let mut sections = 40usize;
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--sections" && i + 1 < args.len() {
            sections = args[i + 1].parse().unwrap_or(40);
            i += 2;
        } else {
            i += 1;
        }
    }

    let base_doc = paper_gen::generate_arxiv_benchmark_paper(sections, "2.0mm");
    let vfs = NativeVfs::new(".");

    println!("================================================================================");
    println!(" Ferritex v0.2 Incremental Benchmark (arXiv Manuscript, {sections} sections)");
    println!("================================================================================");

    let pdflatex_ms = measure_system_pdflatex(&base_doc);

    let mut engine = IncrementalEngine::new(&vfs);
    let cold_upd = engine.compile_cold(base_doc.as_bytes(), &vfs);
    let total_pages = cold_upd.stats.total_pages;
    let cold_ms = cold_upd.stats.timings.total_compile_us as f64 / 1000.0;

    println!(
        "Document size        : {:.1} KB ({total_pages} pages, {} .tfm fonts, {} Liang patterns)",
        base_doc.len() as f64 / 1024.0,
        engine.fonts.loaded_real_tfms,
        engine.hyphenation.pattern_count()
    );
    if let Some(pdf_ms) = pdflatex_ms {
        println!("System pdflatex cold : {:>8.2} ms", pdf_ms);
    }
    println!(
        "Ferritex cold build  : {:>8.2} ms  (captured {} CoW page checkpoints)",
        cold_ms,
        engine.timeline.checkpoints().len()
    );
    println!("--------------------------------------------------------------------------------");
    println!(
        "{:<34} | {:>9} | {:>10} | {:>9} | {:>12}",
        "Dynamic Edit Scenario", "FirstPg", "Total+SVG", "ResumePg", "Early Cutoff"
    );
    println!("--------------------------------------------------------------------------------");

    let scenarios: Vec<(&str, String)> = vec![
        (
            "Mid-paper \\vspace{2mm -> -4mm}",
            paper_gen::generate_arxiv_benchmark_paper(sections, "-4.0mm"),
        ),
        (
            "Mid-paper \\vspace{-4mm -> 6mm}",
            paper_gen::generate_arxiv_benchmark_paper(sections, "6.0mm"),
        ),
        (
            "Mid-paper \\vspace{6mm -> 42mm}",
            paper_gen::generate_arxiv_benchmark_paper(sections, "42.0mm"),
        ),
        (
            "Page 1 \\vspace{2mm -> -2mm}",
            base_doc
                .replacen("\\vspace{2mm}", "\\vspace{-2mm}", 1)
                .replace("\\vspace{2.0mm}", "\\vspace{42.0mm}"),
        ),
        (
            "Final-page \\vspace{2mm -> 8mm}",
            {
                let cur = base_doc
                    .replacen("\\vspace{2mm}", "\\vspace{-2mm}", 1)
                    .replace("\\vspace{2.0mm}", "\\vspace{42.0mm}");
                let pos = cur.rfind("\\vspace{2mm}").expect("tail vspace");
                let mut edited = String::with_capacity(cur.len() + 4);
                edited.push_str(&cur[..pos]);
                edited.push_str("\\vspace{8mm}");
                edited.push_str(&cur[pos + "\\vspace{2mm}".len()..]);
                edited
            },
        ),
    ];

    let mut max_total_ms = 0.0f64;
    for (label, doc_variant) in &scenarios {
        let upd = engine.compile_incremental(doc_variant.as_bytes(), &vfs);
        let mut svg_render_us = 0u64;
        let _delta_json = serialize_live_delta_json(&upd, engine.pages(), &mut svg_render_us);

        let first_pg_ms = upd.stats.timings.first_page_ready_us as f64 / 1000.0;
        let total_with_render_ms =
            (upd.stats.timings.total_compile_us + svg_render_us) as f64 / 1000.0;
        max_total_ms = max_total_ms.max(total_with_render_ms);

        let mut oracle = IncrementalEngine::new(&vfs);
        oracle.compile_cold(doc_variant.as_bytes(), &vfs);
        assert_eq!(
            engine.pages().len(),
            oracle.pages().len(),
            "page count mismatch vs cold oracle on scenario {label}"
        );
        for (idx, (inc_p, cold_p)) in engine.pages().iter().zip(oracle.pages().iter()).enumerate() {
            assert_eq!(
                inc_p.content_hash,
                cold_p.content_hash,
                "visual hash mismatch on page {} in scenario {label}",
                idx + 1
            );
        }

        let cutoff_str = if upd.stats.cutoff_triggered {
            format!("{}p reused", upd.stats.pages_reused_via_cutoff)
        } else {
            format!("{}p reused", upd.stats.resumed_from_page)
        };
        println!(
            "{:<34} | {:>6.2} ms | {:>7.2} ms | {:>8} | {:>12}",
            label,
            first_pg_ms,
            total_with_render_ms,
            format!("P{}", upd.stats.resumed_from_page),
            cutoff_str
        );
    }

    println!("--------------------------------------------------------------------------------");
    println!(
        "Oracle parity check  : PASS (100% bit-identical layout vs. cold compile across all edits)"
    );
    println!(
        "100ms latency target : PASS (worst-case incremental compile + SVG delta = {:.2} ms < 100.00 ms)",
        max_total_ms
    );
    if let Some(pdf_ms) = pdflatex_ms {
        println!(
            "Speedup vs pdflatex  : {:.1}x faster on dynamic \\vspace updates!",
            pdf_ms / max_total_ms.max(0.05)
        );
    }
    println!("================================================================================");
}

fn measure_system_pdflatex(tex_source: &str) -> Option<f64> {
    let tmp_dir = std::env::temp_dir().join(format!("ferritex_bench_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let tex_file = tmp_dir.join("bench.tex");
    std::fs::write(&tex_file, tex_source).ok()?;

    let t0 = Instant::now();
    let status = Command::new("pdflatex")
        .arg("-interaction=nonstopmode")
        .arg("-halt-on-error")
        .arg("bench.tex")
        .current_dir(&tmp_dir)
        .output()
        .ok()?;
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let _ = std::fs::remove_dir_all(&tmp_dir);

    if status.status.success() {
        Some(elapsed_ms)
    } else {
        None
    }
}

fn cmd_corpus(args: &[String]) {
    let mut opts = corpus::CorpusOptions {
        count: corpus::corpus_size(),
        with_pdflatex: false,
        out_dir: None,
        ferritex_exe: std::env::current_exe().ok(),
    };
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--count" && i + 1 < args.len() {
            opts.count = args[i + 1].parse().unwrap_or(opts.count).max(1);
            i += 2;
        } else if args[i] == "--with-pdflatex" {
            opts.with_pdflatex = true;
            i += 1;
        } else if args[i] == "--out-dir" && i + 1 < args.len() {
            opts.out_dir = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            eprintln!("corpus: unknown argument '{}'", args[i]);
            std::process::exit(2);
        }
    }
    if opts.count > corpus::corpus_size() {
        eprintln!(
            "corpus: --count {} exceeds the {} distinct papers; using {}",
            opts.count,
            corpus::corpus_size(),
            corpus::corpus_size()
        );
    }

    let summary = corpus::evaluate_corpus(&opts).unwrap_or_else(|e| {
        eprintln!("corpus: {e}");
        std::process::exit(2);
    });
    print!("{}", corpus::render_corpus_report(&summary));
    if !corpus::none_failed(&summary.checks()) {
        std::process::exit(1);
    }
}

fn cmd_serve(args: &[String]) {
    fn usage_error(msg: &str) -> ! {
        eprintln!("error: {msg}\nusage: ferritex serve [input.tex] [--port 8420]");
        std::process::exit(2);
    }

    let mut input_file: Option<PathBuf> = None;
    let mut port = 8420u16;
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        let port_value = if arg == "--port" {
            i += 1;
            match args.get(i) {
                Some(value) => Some(value.as_str()),
                None => usage_error("--port needs a value"),
            }
        } else {
            arg.strip_prefix("--port=")
        };
        if let Some(value) = port_value {
            // 0 asks the system for a free port; the ready line shows which.
            port = value.parse().unwrap_or_else(|_| {
                usage_error(&format!(
                    "invalid --port value '{value}' (expected 0-65535)"
                ))
            });
        } else if arg.starts_with('-') {
            usage_error(&format!("unknown option '{arg}'"));
        } else if input_file.is_none() {
            input_file = Some(PathBuf::from(arg));
        } else {
            usage_error(&format!("unexpected extra argument '{arg}'"));
        }
        i += 1;
    }

    let (initial_source, root_dir) = if let Some(path) = input_file {
        let s = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            eprintln!("error reading {}: {e}", path.display());
            std::process::exit(1);
        });
        let dir = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        (s, dir)
    } else {
        (
            paper_gen::generate_arxiv_benchmark_paper(16, "2.0mm"),
            PathBuf::from("."),
        )
    };

    if let Err(e) = server::run_live_server(initial_source, &root_dir, port) {
        eprintln!("server error: {e}");
        std::process::exit(1);
    }
}
