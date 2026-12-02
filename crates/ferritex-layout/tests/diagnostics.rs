//! Terminal/log output and diagnostics of a compile, using an in-memory file system
//! (no TeX Live needed; fonts fall back to built-in metrics).

use ferritex_layout::{IncrementalEngine, IncrementalUpdate};
use ferritex_vfs::MemoryVfs;
use ferritex_vm::{JobDate, Severity};

fn compile(files: &[(&str, &str)], main: &str) -> IncrementalUpdate {
    let vfs = MemoryVfs::new();
    for (name, body) in files {
        vfs.insert_file(*name, body.as_bytes().to_vec());
    }
    let mut engine = IncrementalEngine::new(&vfs);
    engine.jobname = String::from("paper");
    engine.main_file_name = String::from("paper.tex");
    // 2026-12-02 14:05 UTC
    engine.job_date = JobDate::from_unix_seconds(1_796_220_300);
    engine.compile_cold(main.as_bytes(), &vfs)
}

fn errors(upd: &IncrementalUpdate) -> Vec<String> {
    upd.diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| format!("{}:{}: {}", d.file, d.span.line, d.message))
        .collect()
}

#[test]
fn message_and_write16_reach_the_terminal_like_tex() {
    let upd = compile(
        &[],
        "\\documentclass{article}\n\\begin{document}\n\\message{one}\\message{two}\n\
         \\immediate\\write16{three}\n\\immediate\\write-1{log only}\nx\n\\end{document}\n",
    );
    assert_eq!(upd.transcript.terminal(), "one two\nthree\n");
    assert!(upd.transcript.log().contains("log only\n"));
    assert!(errors(&upd).is_empty(), "{:?}", errors(&upd));
}

#[test]
fn jobname_and_date_come_from_the_engine() {
    let upd = compile(
        &[],
        "\\documentclass{article}\n\\begin{document}\n\
         \\message{\\jobname/\\the\\year/\\the\\month/\\the\\day/\\the\\time/\\today}\nx\n\\end{document}\n",
    );
    assert_eq!(
        upd.transcript.terminal(),
        "paper/2026/12/2/845/December 2, 2026"
    );
}

#[test]
fn errors_name_the_file_and_line_they_come_from() {
    let upd = compile(
        &[("chap.tex", "First line of the chapter.\n\\nosuchmacro\n")],
        "\\documentclass{article}\n\\begin{document}\n\\input{chap}\n\\input{missing}\n\
         \\begin{nosuchenv}x\\end{nosuchenv}\n$\\nosuchsymbol$\n\\end{document}\n",
    );
    let errs = errors(&upd);
    assert!(errs.contains(&"chap.tex:2: Undefined control sequence \\nosuchmacro".to_string()), "{errs:?}");
    assert!(errs.contains(&"paper.tex:4: I can't find file `missing'".to_string()), "{errs:?}");
    assert!(errs.contains(&"paper.tex:5: Environment nosuchenv undefined".to_string()), "{errs:?}");
    assert!(errs.contains(&"paper.tex:6: Undefined control sequence \\nosuchsymbol".to_string()), "{errs:?}");
    assert!(upd.transcript.terminal().contains("! Undefined control sequence \\nosuchmacro."));
}

#[test]
fn unsupported_packages_and_classes_are_warnings_not_errors() {
    let upd = compile(
        &[],
        "\\documentclass{book}\n\\usepackage{amsmath,fancyhdr}\n\\begin{document}\nx\n\\end{document}\n",
    );
    let warnings: Vec<_> = upd
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings[0].contains("`book'"));
    assert!(warnings[1].contains("`fancyhdr'"));
    assert!(errors(&upd).is_empty());
}

#[test]
fn missing_graphics_are_errors() {
    let upd = compile(
        &[],
        "\\documentclass{article}\n\\usepackage{graphicx}\n\\begin{document}\n\
         \\includegraphics[width=2cm]{nofile}\n\\end{document}\n",
    );
    let errs = errors(&upd);
    assert_eq!(errs.len(), 1, "{errs:?}");
    assert!(errs[0].starts_with("paper.tex:4: File `nofile' not found"), "{errs:?}");
}
