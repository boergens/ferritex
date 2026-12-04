mod corpus;
mod paper_gen;
mod server;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use ferritex_core::FormatSnapshot;
use ferritex_layout::IncrementalEngine;
use ferritex_pdf::write_pdf_report;
use ferritex_render::write_synctex_files;
use ferritex_vfs::{native::NativeVfs, AssetBundle, VirtualFileSystem};
use ferritex_vm::{ResourceLimits, Severity, ENGINE_THREAD_STACK};

fn main() {
    // The engine recurses (nested expansion, boxes, math lists); give it a stack that holds
    // TeX Live's limits (expansion depth 10000, 255 grouping levels). See `ResourceLimits`.
    let worker = std::thread::Builder::new()
        .name(String::from("ferritex"))
        .stack_size(ENGINE_THREAD_STACK)
        .spawn(run_cli)
        .expect("spawn engine thread");
    if worker.join().is_err() {
        std::process::exit(101);
    }
}

/// Limits for engines driven by the CLI: TeX Live's capacities on an `ENGINE_THREAD_STACK`
/// thread, plus the optional budgets given on the command line.
fn cli_limits(max_steps: Option<u64>, max_millis: Option<u64>) -> ResourceLimits {
    ResourceLimits {
        max_steps,
        max_millis,
        ..ResourceLimits::default().with_thread_stack(ENGINE_THREAD_STACK)
    }
}

fn run_cli() {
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
           ferritex initex [plain.tex] [--pure] [-o plain.rtexfmt]\n  \
           ferritex build <input.tex> [--fmt plain.rtexfmt] [--jobname name] [--synctex] [-o output.pdf]\n  \
                          [--step-limit N] [--time-limit-ms N]\n  \
           ferritex bundle [-o web/texlive-core.ftxbundle] [--no-pfb]\n  \
           ferritex bench [--sections 40] [--runs 3] [--out-dir DIR]\n  \
           ferritex corpus [--count 30] [--with-pdflatex] [--out-dir DIR]\n  \
           ferritex serve [input.tex] [--port 8420] [--step-limit N] [--time-limit-ms N]"
    );
}

fn cmd_initex(args: &[String]) {
    let mut input_name = String::from("plain.tex");
    let mut output_path = PathBuf::from("plain.rtexfmt");
    let mut pure = false;

    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "-o" && i + 1 < args.len() {
            output_path = PathBuf::from(&args[i + 1]);
            i += 2;
        } else if args[i] == "--pure" {
            pure = true;
            i += 1;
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
    // `--pure`: no native LaTeX layer; latex.ltx and the class/package files define LaTeX.
    let format_label = if pure { format!("{format_label}+pure") } else { format_label.to_string() };
    let (snap, diags, log) =
        IncrementalEngine::dump_initex_format_with_log(&format_label, &format_src, &vfs)
            .unwrap_or_else(|e| {
                eprintln!("initex error: {e}");
                std::process::exit(1);
            });
    let boot_ms = t0.elapsed().as_secs_f64() * 1000.0;
    // Like `tex -ini`, keep the transcript next to the format (`latex.rtexfmt` -> `latex.log`).
    let log_path = output_path.with_extension("log");
    if let Err(e) = std::fs::write(&log_path, log.as_bytes()) {
        eprintln!("warning: could not write {}: {e}", log_path.display());
    }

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
    let mut max_steps: Option<u64> = None;
    let mut max_millis: Option<u64> = None;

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
            "--step-limit" | "--time-limit-ms" => {
                let v = value(i);
                let Ok(n) = v.parse::<u64>() else {
                    eprintln!("error: {a} needs a number, got {v}");
                    std::process::exit(2);
                };
                if a == "--step-limit" {
                    max_steps = Some(n);
                } else {
                    max_millis = Some(n);
                }
                i += 2;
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
        let snap = FormatSnapshot::from_bytes(&fmt_bytes)
            .and_then(|s| s.validate_primitive_ids(ferritex_vm::is_known_primitive).map(|_| s))
            .unwrap_or_else(|e| {
                eprintln!("invalid format {}: {e}", fp.display());
                std::process::exit(1);
            });
        IncrementalEngine::from_format(snap, &vfs)
    } else {
        IncrementalEngine::new(&vfs)
    };
    engine.jobname = jobname.clone();
    engine.limits = cli_limits(max_steps, max_millis);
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
    let warnings = upd
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let approximations = upd.approximation_count;
    for d in &upd.diagnostics {
        let kind = match d.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            // Approximations are listed in the log only, and counted in the summary.
            Severity::Approximation => continue,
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
        let synctex_prep = emit_synctex.then(|| {
            let synctex_path = out_path.with_extension("synctex");
            // pdfTeX's convention `<absolute directory>/./<name>`: viewers and the `synctex`
            // tool match a relative file name against the part after `/./`.
            let dir_abs = std::fs::canonicalize(if root_dir.as_os_str().is_empty() {
                Path::new(".")
            } else {
                root_dir
            })
            .unwrap_or_else(|_| root_dir.to_path_buf());
            let mut files = engine.source_files();
            let main_name = in_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("texput.tex")
                .to_string();
            files[0] = main_name;
            for f in files.iter_mut() {
                if !Path::new(f.as_str()).is_absolute() {
                    *f = format!("{}/./{}", dir_abs.display(), f);
                }
            }
            (synctex_path, files)
        });

        let pdf_t0 = Instant::now();
        let ((pdf_bytes, pdf_warnings, pdf_write_res), synctex_done) =
            if let Some((ref synctex_path, ref files)) = synctex_prep {
                if pages >= 8 {
                    let all_pages = engine.pages();
                    let fonts_ref = &engine.fonts;
                    let vfs_ref = &vfs;
                    let out_ref = &out_path;
                    let (pdf_tuple, stx_res) = ferritex_core::par_join(
                        ferritex_core::WORKER_STACK_SMALL,
                        || {
                            let (pbytes, pwarns) =
                                write_pdf_report(all_pages, Some(fonts_ref), Some(vfs_ref));
                            let pw_res = std::fs::write(out_ref, &pbytes);
                            (pbytes, pwarns, pw_res)
                        },
                        move || {
                            let bytes = write_synctex_files(files, all_pages);
                            std::fs::write(synctex_path, &bytes)
                        },
                    );
                    (pdf_tuple, Some(stx_res))
                } else {
                    let (pbytes, pwarns) =
                        write_pdf_report(engine.pages(), Some(&engine.fonts), Some(&vfs));
                    let pw_res = std::fs::write(&out_path, &pbytes);
                    let sbytes = write_synctex_files(files, engine.pages());
                    let sw_res = std::fs::write(synctex_path, &sbytes);
                    ((pbytes, pwarns, pw_res), Some(sw_res))
                }
            } else {
                let (pbytes, pwarns) =
                    write_pdf_report(engine.pages(), Some(&engine.fonts), Some(&vfs));
                let pw_res = std::fs::write(&out_path, &pbytes);
                ((pbytes, pwarns, pw_res), None)
            };

        for w in &pdf_warnings {
            eprintln!("{}: warning: {w}", in_path.display());
        }
        pdf_warning_count = pdf_warnings.len();
        if let Err(e) = pdf_write_res {
            eprintln!("error writing {}: {e}", out_path.display());
            std::process::exit(1);
        }
        pdf_ms = pdf_t0.elapsed().as_secs_f64() * 1000.0;
        summary.push_str(&format!(
            "Output written on {} ({pages} page{}, {} bytes).",
            out_path.display(),
            if pages == 1 { "" } else { "s" },
            pdf_bytes.len()
        ));
        if let (Some((synctex_path, _)), Some(stx_res)) = (synctex_prep, synctex_done) {
            if let Err(e) = stx_res {
                eprintln!("error writing {}: {e}", synctex_path.display());
                std::process::exit(1);
            }
            summary.push_str(&format!("\nSyncTeX written on {}.", synctex_path.display()));
        }
    }
    let total_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let warnings = warnings + pdf_warning_count;
    summary.push_str(&format!(
        "\n{errors} error{}, {warnings} warning{}, {approximations} approximation{}. Setup {setup_ms:.1} ms, typesetting {compile_ms:.1} ms, PDF {pdf_ms:.1} ms, total {total_ms:.1} ms.",
        if errors == 1 { "" } else { "s" },
        if warnings == 1 { "" } else { "s" },
        if approximations == 1 { "" } else { "s" },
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
        "cmbx5", "cmbx6", "cmbx7", "cmbx8", "cmbx9", "cmbx10", "cmbx12",
        "cmti7", "cmti8", "cmti9", "cmti10", "cmti12",
        "cmbxti10",
        "cmsl8", "cmsl9", "cmsl10",
        "cmtt8", "cmtt9", "cmtt10", "cmtt12",
        "cmss10", "cmssbx10", "cmcsc10",
        "msam10", "msbm10", "eufm10",
        // TS1 text companion fonts (\textsection, \pounds, ... since LaTeX 2020)
        "tcrm0700", "tcrm0800", "tcrm0900", "tcrm1000", "tcrm1095", "tcrm1200",
        "tcti1000", "tcbx1000",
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
    let mut runs = 3usize;
    let mut out_dir: Option<PathBuf> = None;
    let mut i = 0usize;
    while i < args.len() {
        if args[i] == "--sections" && i + 1 < args.len() {
            sections = args[i + 1].parse().unwrap_or(40).max(1);
            i += 2;
        } else if args[i] == "--runs" && i + 1 < args.len() {
            runs = args[i + 1].parse().unwrap_or(3).max(1);
            i += 2;
        } else if args[i] == "--out-dir" && i + 1 < args.len() {
            out_dir = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            eprintln!("bench: unknown argument '{}'", args[i]);
            std::process::exit(2);
        }
    }

    use corpus::reference;
    use corpus::{Check, EditSample, OracleComparison};

    let base = paper_gen::BenchPaper::new(sections);
    let base_doc = base.render();
    let vfs = NativeVfs::new(".");
    let work = reference::WorkDir::new("bench", out_dir.as_deref()).unwrap_or_else(|e| {
        eprintln!("bench: cannot create work directory: {e}");
        std::process::exit(2);
    });
    let mut checks: Vec<Check> = Vec::new();
    let rule = "=".repeat(104);
    let thin = "-".repeat(104);

    println!("{rule}");
    println!(
        " Ferritex benchmark: synthetic {sections}-section paper (article + amsmath, {:.1} KB of source; not an arXiv paper)",
        base_doc.len() as f64 / 1024.0
    );
    println!("{rule}");
    let pdflatex_version = system_pdflatex_version();
    println!(
        "Tools: pdflatex: {} | pdftotext: {} | pdfinfo: {} | process timings: {runs} run(s) each",
        pdflatex_version.as_deref().unwrap_or("NOT FOUND"),
        if reference::tool_available("pdftotext", "-v") { "found" } else { "NOT FOUND" },
        if reference::tool_available("pdfinfo", "-v") { "found" } else { "NOT FOUND" },
    );

    // [1] End-to-end cold builds in separate processes.
    println!("{thin}");
    println!("[1] Cold build of the whole document, separate processes, wall clock (min / median of {runs})");
    println!("    Both include process start-up, loading fonts (and pdflatex's format) and writing the PDF.");
    let pdflatex = measure_system_pdflatex(&base_doc, &work.path, runs, pdflatex_version.is_some());
    let mut pdflatex_median = None;
    match &pdflatex {
        PdflatexBench::Missing => {
            println!("    pdflatex       : not found on PATH -- no reference timing, no output comparison");
        }
        PdflatexBench::Failed(err) => {
            println!("    pdflatex       : FAILED: {err}");
            checks.push(Check::new("pdflatex compiles the benchmark document", false, err.clone()));
        }
        PdflatexBench::Ok { totals, first_pass, passes, .. } => {
            pdflatex_median = Some(reference::median(totals));
            println!(
                "    pdflatex       : {:>8.1} / {:>8.1} ms  ({passes} passes; a 2nd pass is needed to resolve \\cite; 1st pass alone {:.1} / {:.1} ms)",
                min_of(totals),
                reference::median(totals),
                min_of(first_pass),
                reference::median(first_pass)
            );
            checks.push(Check::new(
                "pdflatex compiles the benchmark document",
                true,
                format!("{passes} passes"),
            ));
        }
    }
    let exe = std::env::current_exe().ok();
    let mut ftx_times = Vec::new();
    // No PDF (or no process): nothing to time or compare.
    let mut ftx_failure: Option<String> = None;
    // A PDF was written but the process exited non-zero (it reported errors).
    let mut ftx_exit_note: Option<String> = None;
    let mut ftx_pdf: Option<PathBuf> = None;
    for run in 0..runs {
        let Some(exe) = &exe else {
            ftx_failure = Some("cannot locate the ferritex binary (current_exe)".into());
            break;
        };
        let dir = work.path.join(format!("ferritex-run{}", run + 1));
        if let Err(e) = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join("bench.tex"), &base_doc))
        {
            ftx_failure = Some(format!("cannot write {}: {e}", dir.display()));
            break;
        }
        match reference::run_ferritex_build(exe, &dir, "bench.tex", "bench.pdf") {
            Ok(r) if dir.join("bench.pdf").is_file() => {
                ftx_times.push(r.wall_ms);
                ftx_pdf = Some(dir.join("bench.pdf"));
                if !r.success && ftx_exit_note.is_none() {
                    ftx_exit_note = Some(format!(
                        "{}: {}",
                        reference::exit_text(&r),
                        reference::first_output_line(&r)
                    ));
                }
            }
            Ok(r) => {
                ftx_failure = Some(format!(
                    "no PDF written; {}: {}",
                    reference::exit_text(&r),
                    reference::first_output_line(&r)
                ));
                break;
            }
            Err(e) => {
                ftx_failure = Some(e.to_string());
                break;
            }
        }
    }
    match &ftx_failure {
        None => {
            println!(
                "    ferritex build : {:>8.1} / {:>8.1} ms{}",
                min_of(&ftx_times),
                reference::median(&ftx_times),
                ftx_exit_note
                    .as_deref()
                    .map(|n| format!("  (PDF written, but {n})"))
                    .unwrap_or_default()
            );
            if let Some(p) = pdflatex_median {
                println!(
                    "    ratio of medians pdflatex / ferritex build: {:.1}x -- equal work only if the outputs match, see [3]",
                    p / reference::median(&ftx_times).max(0.001)
                );
            }
        }
        Some(err) => println!("    ferritex build : FAILED: {err}"),
    }

    // [2] In-process numbers for the same document.
    println!("{thin}");
    println!("[2] Ferritex in-process, same document (one run)");
    let index_t0 = Instant::now();
    let _ = vfs.read_tfm("cmr10");
    let index_ms = index_t0.elapsed().as_secs_f64() * 1000.0;
    let t0 = Instant::now();
    let mut engine = corpus::new_engine(&vfs, "bench.tex");
    let engine_new_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let cold_upd = engine.compile_cold(base_doc.as_bytes(), &vfs);
    let cold_ms = cold_upd.stats.timings.total_compile_us as f64 / 1000.0;
    let ftx_pages = engine.pages().len();
    let pdf_t0 = Instant::now();
    let (pdf_bytes, pdf_warnings) =
        write_pdf_report(engine.pages(), Some(&engine.fonts), Some(&vfs));
    let pdf_ms = pdf_t0.elapsed().as_secs_f64() * 1000.0;
    let svg_t0 = Instant::now();
    let _svgs = ferritex_render::render_pages_svg_with_vfs(engine.pages(), Some(&vfs));
    let svg_all_ms = svg_t0.elapsed().as_secs_f64() * 1000.0;
    let mut diags = corpus::DiagnosticCounts::from_diagnostics(&cold_upd.diagnostics);
    for w in pdf_warnings {
        diags.add_warning(format!("PDF: {w}"));
    }
    println!(
        "    {:<60}: {index_ms:>8.2} ms",
        "TeX Live file index from ls-R (first lookup, once per process)"
    );
    println!(
        "    {:<60}: {engine_new_ms:>8.2} ms",
        format!(
            "engine construction (TFM fonts, {} hyphenation patterns)",
            engine.hyphenation.pattern_count()
        )
    );
    println!(
        "    {:<60}: {cold_ms:>8.2} ms",
        format!(
            "cold compile ({ftx_pages} pages, {} checkpoints)",
            engine.timeline.checkpoints().len()
        )
    );
    println!(
        "    {:<60}: {pdf_ms:>8.2} ms",
        format!("PDF write ({:.0} KB, fonts embedded)", pdf_bytes.len() as f64 / 1024.0)
    );
    println!(
        "    {:<60}: {:>8.2} ms",
        "sum (compare with `ferritex build` in [1])",
        index_ms + engine_new_ms + cold_ms + pdf_ms
    );
    println!(
        "    {:<60}: {svg_all_ms:>8.2} ms",
        format!("(not in the sum) SVG of all {ftx_pages} pages")
    );
    println!(
        "    Ferritex diagnostics: {} error(s), {} warning(s){}{}",
        diags.errors,
        diags.warnings,
        diags
            .first_error
            .as_deref()
            .map(|e| format!("; first error {e}"))
            .unwrap_or_default(),
        diags
            .first_warning
            .as_deref()
            .map(|w| format!("; first warning {w}"))
            .unwrap_or_default()
    );
    checks.push(Check::new(
        "Ferritex compiles the benchmark document without errors",
        diags.errors == 0 && ftx_failure.is_none() && ftx_exit_note.is_none(),
        match (&ftx_failure, &ftx_exit_note, &diags.first_error) {
            (Some(f), _, _) => format!("`ferritex build` failed: {f}"),
            (None, _, Some(e)) => format!("{} error(s), first: {e}", diags.errors),
            (None, Some(n), None) => format!("`ferritex build` {n}"),
            (None, None, None) => format!("`ferritex build` exit 0, in-process {ftx_pages} pages"),
        },
    ));

    // [3] Output comparison.
    println!("{thin}");
    println!("[3] Output compared with pdflatex's");
    match (&pdflatex, &ftx_pdf) {
        (PdflatexBench::Ok { pdf, log_pages, .. }, Some(ftx_pdf)) => {
            let fid = reference::compare_pdfs(ftx_pdf, pdf, Some(ftx_pages), *log_pages);
            match (fid.ferritex_pages, fid.pdflatex_pages) {
                (Some(f), Some(p)) => {
                    println!("    pages              : ferritex {f}, pdflatex {p}");
                    checks.push(Check::new(
                        "Page count equal to pdflatex's",
                        f.abs_diff(p) <= reference::MAX_PAGE_COUNT_DIFF,
                        format!("ferritex {f}, pdflatex {p}"),
                    ));
                }
                _ => checks.push(Check::not_run("Page count equal to pdflatex's", "page count unknown")),
            }
            match &fid.text {
                Some(Ok(t)) => {
                    println!(
                        "    words (pdftotext)  : ferritex {}, pdflatex {}, common in order {}",
                        t.candidate_words, t.reference_words, t.common_in_order
                    );
                    println!(
                        "    recall / precision : {:.3} / {:.3}   (share of pdflatex's words found in order in Ferritex's text / the converse)",
                        t.recall(),
                        t.precision()
                    );
                    checks.push(Check::new(
                        "Text close to pdflatex's",
                        t.recall() >= reference::MIN_TEXT_RECALL
                            && t.precision() >= reference::MIN_TEXT_PRECISION,
                        format!(
                            "recall {:.3}, precision {:.3} (need >= {} and >= {})",
                            t.recall(),
                            t.precision(),
                            reference::MIN_TEXT_RECALL,
                            reference::MIN_TEXT_PRECISION
                        ),
                    ));
                }
                Some(Err(why)) => {
                    println!("    text               : not compared ({why})");
                    checks.push(Check::not_run("Text close to pdflatex's", why.clone()));
                }
                None => checks.push(Check::not_run("Text close to pdflatex's", "not run")),
            }
        }
        (PdflatexBench::Missing, _) => {
            println!("    not compared: pdflatex not found on PATH");
            checks.push(Check::not_run("Output close to pdflatex's", "pdflatex not found on PATH"));
        }
        (PdflatexBench::Failed(_), _) => {
            println!("    not compared: pdflatex failed (see [1])");
            checks.push(Check::not_run("Output close to pdflatex's", "pdflatex failed"));
        }
        (_, None) => {
            println!("    not compared: `ferritex build` produced no PDF (see [1])");
            checks.push(Check::not_run("Output close to pdflatex's", "no Ferritex PDF"));
        }
    }

    // [4] Incremental edits.
    println!("{thin}");
    println!("[4] Incremental edits, in-process. Each row edits the source left by the row above; the same");
    println!("    source is then compiled cold in a fresh engine and compared page by page (\"vs cold\").");
    println!("    kept = pages before the edit, reused unchanged | recomp = pages typeset again |");
    println!("    cutoff = old pages after the edit reused because early cutoff fired | total = compile + SVG delta");
    let mut planted = base.clone();
    planted.plant_newpage = true;
    let variants = [
        (
            "A: no planted \\newpage (the default document)".to_string(),
            base.clone(),
        ),
        (
            format!(
                "B: \\newpage planted before section {} (page boundaries after it line up again)",
                planted.appendix_section()
            ),
            planted,
        ),
    ];
    let mut all_rows: Vec<(String, EditSample, OracleComparison)> = Vec::new();
    for (vname, paper) in &variants {
        let (cold_ms, pages, rows) = run_edit_variant(paper, &vfs);
        println!("    Variant {vname}: cold compile {cold_ms:.2} ms, {pages} pages");
        println!(
            "    {:<38} | {:>7} | {:>8} | {:>6} | {:>8} | {:>8} | {:>4} | {:>6} | {:>6} | {}",
            "Edit", "1st pg", "compile", "SVG", "total ms", "cold ms", "kept", "recomp", "cutoff", "vs cold"
        );
        for (label, sample, cold_same_ms, cmp) in &rows {
            let verdict = if !cmp.layout_equal() {
                format!(
                    "LAYOUT DIFFERS ({})",
                    cmp.first_layout_difference.as_deref().unwrap_or("?")
                )
            } else if !cmp.spans_equal() {
                format!("layout equal, spans differ on {} page(s)", cmp.span_mismatch_pages.len())
            } else {
                "equal".to_string()
            };
            let slower = if sample.total_ms() > *cold_same_ms { "*" } else { " " };
            println!(
                "    {:<38} | {:>7.2} | {:>8.2} | {:>6.2} | {:>7.2}{slower} | {:>8.2} | {:>4} | {:>6} | {:>6} | {}",
                label,
                sample.first_page_ms,
                sample.compile_ms,
                sample.svg_ms,
                sample.total_ms(),
                cold_same_ms,
                sample.kept_before_edit,
                sample.recompiled,
                sample.reused_by_cutoff,
                verdict
            );
            all_rows.push((format!("{}: {label}", &vname[..1]), *sample, cmp.clone()));
        }
    }
    println!("    * = the incremental update took longer than a cold compile of the same source");
    let n = all_rows.len();
    let layout_ok = all_rows.iter().filter(|r| r.2.layout_equal()).count();
    let spans_ok = all_rows.iter().filter(|r| r.2.spans_equal()).count();
    let first_layout_bad = all_rows.iter().find(|r| !r.2.layout_equal());
    let first_span_bad = all_rows.iter().find(|r| !r.2.spans_equal());
    checks.push(Check::new(
        "Incremental == cold compile (page layout, spans ignored)",
        layout_ok == n,
        match first_layout_bad {
            None => format!("{layout_ok}/{n} edits"),
            Some((l, _, c)) => format!(
                "{layout_ok}/{n} edits; first: {l}: {}",
                c.first_layout_difference.as_deref().unwrap_or("?")
            ),
        },
    ));
    checks.push(Check::new(
        "Incremental == cold compile (source spans)",
        spans_ok == n,
        match first_span_bad {
            None => format!("{spans_ok}/{n} edits"),
            Some((l, _, c)) => format!(
                "{spans_ok}/{n} edits; first: {l}: {}",
                c.first_span_difference.as_deref().unwrap_or("?")
            ),
        },
    ));
    let worst = all_rows
        .iter()
        .max_by(|a, b| a.1.total_ms().total_cmp(&b.1.total_ms()));
    if let Some((label, s, _)) = worst {
        checks.push(Check::new(
            &format!(
                "Edit latency (incremental compile + SVG delta) < {:.0} ms",
                corpus::EDIT_LATENCY_TARGET_MS
            ),
            s.total_ms() < corpus::EDIT_LATENCY_TARGET_MS,
            format!("worst {:.2} ms ({label})", s.total_ms()),
        ));
        if let Some(p) = pdflatex_median {
            println!(
                "    For scale: the worst edit above took {:.2} ms in-process; a pdflatex rebuild of the document took {:.1} ms",
                s.total_ms(),
                p
            );
            println!("    (process wall time). The two are not the same work: no PDF is written for an edit.");
        }
    }

    // [5] Large document (10x scale, ~280 pages, cross-referenced two-pass compilation).
    println!("{thin}");
    let large_sections = sections.saturating_mul(10).max(465);
    let large_doc = paper_gen::generate_large_xref_benchmark_paper(large_sections);
    println!(
        "[5] Large document ({large_sections} sections, {:.1} KB, cross-referenced 2-pass build, in-process)",
        large_doc.len() as f64 / 1024.0
    );
    let mut large_engine = corpus::new_engine(&vfs, "bench-large.tex");
    let large_upd = large_engine.compile_cold(large_doc.as_bytes(), &vfs);
    let large_compile_ms = large_upd.stats.timings.total_compile_us as f64 / 1000.0;
    let large_pages = large_engine.pages().len();
    let large_pdf_t0 = Instant::now();
    let (large_pdf_bytes, large_pdf_warns) =
        write_pdf_report(large_engine.pages(), Some(&large_engine.fonts), Some(&vfs));
    let large_pdf_ms = large_pdf_t0.elapsed().as_secs_f64() * 1000.0;
    let large_svg_t0 = Instant::now();
    let large_svgs = ferritex_render::render_pages_svg_with_vfs(large_engine.pages(), Some(&vfs));
    let large_svg_ms = large_svg_t0.elapsed().as_secs_f64() * 1000.0;
    let large_stx_t0 = Instant::now();
    let large_stx_bytes = write_synctex_files(&["bench-large.tex".to_string()], large_engine.pages());
    let large_stx_ms = large_stx_t0.elapsed().as_secs_f64() * 1000.0;
    let large_errors = large_upd
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    println!(
        "    {:<60}: {large_compile_ms:>8.2} ms",
        format!(
            "cold 2-pass compile ({large_pages} pages, {} checkpoints)",
            large_engine.timeline.checkpoints().len()
        )
    );
    println!(
        "    {:<60}: {large_pdf_ms:>8.2} ms",
        format!(
            "PDF write ({:.0} KB, {} warnings)",
            large_pdf_bytes.len() as f64 / 1024.0,
            large_pdf_warns.len()
        )
    );
    println!(
        "    {:<60}: {large_svg_ms:>8.2} ms",
        format!("SVG of all {} pages", large_svgs.len())
    );
    println!(
        "    {:<60}: {large_stx_ms:>8.2} ms",
        format!("SyncTeX of all {large_pages} pages ({:.0} KB)", large_stx_bytes.len() as f64 / 1024.0)
    );
    checks.push(Check::new(
        "Large cross-referenced document (~280 pages) compiles without errors",
        large_errors == 0 && large_pages >= 200,
        format!("{large_pages} pages, {large_errors} error(s)"),
    ));

    println!("{thin}");
    if out_dir.is_some() {
        println!("Sources and PDFs kept in {}", work.path.display());
    }
    println!("Checks:");
    print!("{}", corpus::render_checks(&checks));
    println!("{rule}");
    drop(work);
    if !corpus::none_failed(&checks) {
        std::process::exit(1);
    }
}

fn min_of(v: &[f64]) -> f64 {
    v.iter().copied().fold(f64::INFINITY, f64::min)
}

/// The edit scenarios of `bench`, applied one after another: `(label, document state)`.
fn bench_edit_scenarios(base: &paper_gen::BenchPaper) -> Vec<(String, paper_gen::BenchPaper)> {
    let mid = base.mid_section();
    let mut cur = base.clone();
    let mut out = Vec::new();
    let mut step = |label: String, f: &dyn Fn(&mut paper_gen::BenchPaper)| {
        f(&mut cur);
        out.push((label, cur.clone()));
    };
    step(format!("sec {mid} \\vspace 2.0mm -> -4.0mm"), &|p| p.mid_vspace = "-4.0mm".into());
    step(format!("sec {mid} \\vspace -4.0mm -> 6.0mm"), &|p| p.mid_vspace = "6.0mm".into());
    step(format!("sec {mid} \\vspace 6.0mm -> 42.0mm"), &|p| p.mid_vspace = "42.0mm".into());
    step(format!("sec {mid}: insert one word"), &|p| p.mid_extra_word = true);
    step("page 1 \\vspace 2mm -> -2mm".into(), &|p| p.top_vspace = "-2mm".into());
    step("last page \\vspace 2mm -> 8mm".into(), &|p| p.tail_vspace = "8mm".into());
    step("no change (same source again)".into(), &|_| {});
    out
}

/// Cold-compile `paper`, then run every edit scenario incrementally on the same engine and
/// compare each result with a cold compile of the same source in a fresh engine.
/// Returns `(cold compile ms, pages, rows)`; a row is `(label, edit, cold ms of that source, oracle)`.
fn run_edit_variant(
    paper: &paper_gen::BenchPaper,
    vfs: &NativeVfs,
) -> (f64, usize, Vec<(String, corpus::EditSample, f64, corpus::OracleComparison)>) {
    let mut engine = corpus::new_engine(vfs, "bench.tex");
    let cold = engine.compile_cold(paper.render().as_bytes(), vfs);
    let cold_ms = cold.stats.timings.total_compile_us as f64 / 1000.0;
    let pages = engine.pages().len();
    let mut rows = Vec::new();
    for (label, state) in bench_edit_scenarios(paper) {
        let src = state.render();
        let upd = engine.compile_incremental(src.as_bytes(), vfs);
        let svg_us = corpus::time_svg_delta(&upd, engine.pages(), vfs);
        let sample = corpus::EditSample::from_update(&upd, svg_us);
        let mut oracle = corpus::new_engine(vfs, "bench.tex");
        let oracle_upd = oracle.compile_cold(src.as_bytes(), vfs);
        let cold_same_ms = oracle_upd.stats.timings.total_compile_us as f64 / 1000.0;
        let cmp = corpus::compare_with_cold(engine.pages(), oracle.pages());
        rows.push((label, sample, cold_same_ms, cmp));
    }
    (cold_ms, pages, rows)
}

enum PdflatexBench {
    Missing,
    Failed(String),
    Ok {
        /// Wall time of all passes, per run.
        totals: Vec<f64>,
        first_pass: Vec<f64>,
        passes: usize,
        pdf: PathBuf,
        log_pages: Option<usize>,
    },
}

/// First line of `pdflatex --version`, or `None` if pdflatex cannot be started.
fn system_pdflatex_version() -> Option<String> {
    let out = Command::new("pdflatex").arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.lines().next().unwrap_or("pdflatex").trim().to_string())
}

/// Time `runs` cold pdflatex builds of `tex_source`, each in a fresh directory (so no `.aux`
/// from an earlier run helps), rerunning within a build until cross-references settle.
fn measure_system_pdflatex(tex_source: &str, work: &Path, runs: usize, available: bool) -> PdflatexBench {
    if !available {
        return PdflatexBench::Missing;
    }
    let mut totals = Vec::new();
    let mut first_pass = Vec::new();
    let mut last = None;
    for run in 0..runs {
        let dir = work.join(format!("pdflatex-run{}", run + 1));
        if let Err(e) = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join("bench.tex"), tex_source))
        {
            return PdflatexBench::Failed(format!("cannot write {}: {e}", dir.display()));
        }
        match corpus::reference::run_pdflatex(&dir, "bench.tex") {
            Err(corpus::reference::RunError::Missing(_)) => return PdflatexBench::Missing,
            Err(e) => return PdflatexBench::Failed(e.to_string()),
            Ok(r) if !r.ok() => {
                return PdflatexBench::Failed(r.error.unwrap_or_else(|| "no PDF written".into()))
            }
            Ok(r) => {
                totals.push(r.total_ms());
                first_pass.push(r.pass_ms[0]);
                last = Some(r);
            }
        }
    }
    let last = last.expect("runs >= 1");
    PdflatexBench::Ok {
        totals,
        first_pass,
        passes: last.pass_ms.len(),
        pdf: last.pdf_path,
        log_pages: last.log_pages,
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
        eprintln!(
            "error: {msg}\nusage: ferritex serve [input.tex] [--port 8420] [--step-limit N] \
             [--time-limit-ms N]"
        );
        std::process::exit(2);
    }

    let mut input_file: Option<PathBuf> = None;
    let mut port = 8420u16;
    // A runaway document must not hang the server: 30 s per compile unless told otherwise.
    let mut max_steps: Option<u64> = None;
    let mut max_millis: Option<u64> = Some(30_000);
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--step-limit" || arg == "--time-limit-ms" {
            i += 1;
            let Some(n) = args.get(i).and_then(|v| v.parse::<u64>().ok()) else {
                usage_error(&format!("{arg} needs a number"));
            };
            if arg == "--step-limit" {
                max_steps = Some(n);
            } else {
                // 0 turns the time limit off.
                max_millis = (n > 0).then_some(n);
            }
            i += 1;
            continue;
        }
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

    let limits = cli_limits(max_steps, max_millis);
    if let Err(e) = server::run_live_server(initial_source, &root_dir, port, limits) {
        eprintln!("server error: {e}");
        std::process::exit(1);
    }
}
