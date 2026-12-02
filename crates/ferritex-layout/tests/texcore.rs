//! Differential test of the TeX core against pdfTeX.
//!
//! `tests/texcore/cases/<group>.txt` holds plain-TeX snippets that report results on the
//! terminal (`\S\macro` writes `>> \meaning\macro`). `tests/texcore/expected/<group>.txt`
//! holds pdfTeX's output for the same snippets (regenerate with `generate.py`).
//!
//! The test is a ratchet: every case not listed in `known_failures.txt` must match pdfTeX,
//! and every listed case must still fail (remove it from the list once it is fixed).
//!
//! Environment: `FERRITEX_TEXCORE_FILTER=<substring>` runs a subset,
//! `FERRITEX_TEXCORE_VERBOSE=1` prints every mismatch.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use ferritex_core::FormatSnapshot;
use ferritex_layout::IncrementalEngine;
use ferritex_vfs::{native::NativeVfs, VirtualFileSystem};

fn suite_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/texcore")
}

fn parse_sections(text: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in text.split('\n') {
        if let Some(name) = line.strip_prefix("=== ") {
            out.push((name.trim().to_string(), Vec::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push(line.to_string());
        }
    }
    out
}

struct Case {
    group: String,
    name: String,
    code: String,
    expected: Vec<String>,
}

fn load_cases() -> Vec<Case> {
    let dir = suite_dir();
    let mut groups: Vec<PathBuf> = std::fs::read_dir(dir.join("cases"))
        .expect("cases dir")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .collect();
    groups.sort();
    let mut cases = Vec::new();
    for g in groups {
        let group = g.file_stem().unwrap().to_string_lossy().to_string();
        let code = std::fs::read_to_string(&g).expect("read cases");
        let exp_path = dir.join("expected").join(format!("{group}.txt"));
        let exp_text = std::fs::read_to_string(&exp_path)
            .unwrap_or_else(|_| panic!("missing {}; run generate.py", exp_path.display()));
        let expected: BTreeMap<String, Vec<String>> = parse_sections(&exp_text)
            .into_iter()
            .map(|(n, lines)| (n, lines.into_iter().filter(|l| l.starts_with(">> ")).collect()))
            .collect();
        for (name, body) in parse_sections(&code) {
            let exp = expected
                .get(&name)
                .unwrap_or_else(|| panic!("no expected output for {group}/{name}; run generate.py"))
                .clone();
            cases.push(Case {
                group: group.clone(),
                code: body.join("\n").trim_matches('\n').to_string(),
                name,
                expected: exp,
            });
        }
    }
    cases
}

fn boot_plain() -> Option<FormatSnapshot> {
    let vfs = NativeVfs::new(".");
    let src = vfs.read_file("plain.tex")?;
    let (snap, _diags) = IncrementalEngine::dump_initex_format("plain", &src, &vfs).ok()?;
    Some(snap)
}

fn run_case(snap: FormatSnapshot, prelude: String, code: String, n: usize) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("ferritex-texcore-{}-{n}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    // Fixture files (tests/texcore/files/*) are in the working directory of every case.
    if let Ok(entries) = std::fs::read_dir(suite_dir().join("files")) {
        for e in entries.flatten() {
            let _ = std::fs::copy(e.path(), dir.join(e.file_name()));
        }
    }
    let vfs = NativeVfs::new(&dir);
    let mut engine = IncrementalEngine::from_format(snap, &vfs);
    engine.jobname = String::from("case");
    engine.main_file_name = String::from("case.tex");
    engine.max_print_line = 100_000;
    let source = format!("{prelude}{code}\n\\end\n");
    let upd = engine.compile_cold(source.as_bytes(), &vfs);
    let _ = std::fs::remove_dir_all(&dir);
    upd.transcript
        .terminal()
        .split('\n')
        .filter(|l| l.starts_with(">> "))
        .map(|l| l.trim_end().to_string())
        .collect()
}

#[test]
fn tex_core_matches_pdftex() {
    let Some(snap) = boot_plain() else {
        eprintln!("texcore: plain.tex not found (TeX Live missing); skipping");
        return;
    };
    let dir = suite_dir();
    let prelude = std::fs::read_to_string(dir.join("prelude.tex")).expect("prelude");
    let known: BTreeSet<String> = std::fs::read_to_string(dir.join("known_failures.txt"))
        .unwrap_or_default()
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    let filter = std::env::var("FERRITEX_TEXCORE_FILTER").ok();
    let verbose = std::env::var("FERRITEX_TEXCORE_VERBOSE").is_ok();

    let mut failing = BTreeSet::new();
    let mut total = 0usize;
    let mut report = String::new();
    for (n, case) in load_cases().into_iter().enumerate() {
        if filter.as_deref().is_some_and(|f| !case.name.contains(f)) {
            continue;
        }
        total += 1;
        let (tx, rx) = mpsc::channel();
        let (snap_c, prelude_c, code_c) = (snap.clone(), prelude.clone(), case.code.clone());
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || {
                let _ = tx.send(run_case(snap_c, prelude_c, code_c, n));
            })
            .expect("spawn");
        let got = match rx.recv_timeout(Duration::from_secs(20)) {
            Ok(lines) => lines,
            Err(_) => vec![String::from("<timeout or crash>")],
        };
        if got != case.expected {
            failing.insert(case.name.clone());
            if verbose || !known.contains(&case.name) {
                report.push_str(&format!(
                    "--- {}/{}\n    code:     {}\n    pdftex:   {}\n    ferritex: {}\n",
                    case.group,
                    case.name,
                    case.code.replace('\n', "\\n "),
                    case.expected.join(" ;; "),
                    got.join(" ;; "),
                ));
            }
        }
    }

    let regressions: Vec<_> = failing.difference(&known).cloned().collect();
    let fixed: Vec<_> = if filter.is_none() {
        known.difference(&failing).cloned().collect()
    } else {
        Vec::new()
    };
    eprintln!(
        "texcore: {}/{} cases match pdfTeX ({} known failures)",
        total - failing.len(),
        total,
        known.len()
    );
    if !report.is_empty() {
        eprintln!("{report}");
    }
    assert!(
        regressions.is_empty(),
        "cases that should match pdfTeX but don't (fix them, or add to known_failures.txt with a reason): {regressions:?}"
    );
    assert!(
        fixed.is_empty(),
        "cases now matching pdfTeX: remove them from known_failures.txt: {fixed:?}"
    );
}
