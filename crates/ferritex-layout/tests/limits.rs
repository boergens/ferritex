//! TeX's capacity limits and the run budgets: runaway input must stop with TeX's
//! "TeX capacity exceeded" error (or an interruption) quickly and in little memory, never
//! with unbounded growth or a native stack overflow. Uses an in-memory file system.

use ferritex_layout::IncrementalEngine;
use ferritex_vfs::MemoryVfs;
use ferritex_vm::{ResourceLimits, Severity, ENGINE_THREAD_STACK};

/// Compile `main` (plus `files`) with `limits` on a thread with the engine's stack and
/// return the error messages.
fn errors_with(files: &[(&str, String)], main: String, limits: ResourceLimits) -> Vec<String> {
    let files: Vec<(String, String)> =
        files.iter().map(|(n, b)| (n.to_string(), b.clone())).collect();
    std::thread::Builder::new()
        .stack_size(ENGINE_THREAD_STACK)
        .spawn(move || {
            let vfs = MemoryVfs::new();
            for (name, body) in &files {
                vfs.insert_file(name, body.as_bytes().to_vec());
            }
            let mut engine = IncrementalEngine::new(&vfs);
            engine.limits = limits;
            let upd = engine.compile_cold(main.as_bytes(), &vfs);
            upd.diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .map(|d| d.message.clone())
                .collect()
        })
        .expect("spawn")
        .join()
        .expect("engine thread must not crash")
}

fn tex_limits() -> ResourceLimits {
    ResourceLimits::default().with_thread_stack(ENGINE_THREAD_STACK)
}

fn errors(main: &str) -> Vec<String> {
    errors_with(&[], main.to_string(), tex_limits())
}

fn assert_stops_with(errs: &[String], msg: &str) {
    assert_eq!(errs.last().map(String::as_str), Some(msg), "errors: {errs:?}");
}

#[test]
fn non_tail_recursion_overflows_the_input_stack() {
    assert_stops_with(
        &errors("\\def\\a{\\a\\a}\\a\n"),
        "TeX capacity exceeded, sorry [input stack size=10000]",
    );
}

#[test]
fn tail_recursion_runs_in_constant_space_until_the_step_budget() {
    // Without a budget this loops forever, like TeX; the input stack must not grow, so a
    // tight input stack limit is never hit before the budget runs out.
    let limits = ResourceLimits {
        stack_size: 50,
        max_steps: Some(200_000),
        ..tex_limits()
    };
    let errs = errors_with(&[], "\\def\\a{\\a}\\a\n".into(), limits);
    assert_stops_with(&errs, "interrupted: step limit reached");
    let limits = ResourceLimits {
        max_millis: Some(100),
        ..tex_limits()
    };
    let errs = errors_with(&[], "\\def\\a{\\a}\\a\n".into(), limits);
    assert_stops_with(&errs, "interrupted: time limit reached");
}

#[test]
fn growing_token_lists_exhaust_main_memory() {
    let limits = ResourceLimits {
        main_memory: 100_000,
        ..tex_limits()
    };
    let errs = errors_with(&[], "\\def\\a#1{\\a{#1#1}}\\a x\n".into(), limits);
    assert_stops_with(&errs, "TeX capacity exceeded, sorry [main memory size=100000]");
    // A runaway `\edef` body grows without bound in TeX too.
    let errs = errors_with(&[], "\\def\\b{x\\b}\\edef\\a{\\b}\n".into(), limits);
    assert_stops_with(&errs, "TeX capacity exceeded, sorry [main memory size=100000]");
    // So does a paragraph that never ends, and a box that is never closed.
    let errs = errors_with(&[], "\\def\\a{x\\a}\\a\n".into(), limits);
    assert_stops_with(&errs, "TeX capacity exceeded, sorry [main memory size=100000]");
    let errs = errors_with(&[], "\\setbox0\\vbox{\\def\\a{\\hbox{}\\a}\\a}\n".into(), limits);
    assert_stops_with(&errs, "TeX capacity exceeded, sorry [main memory size=100000]");
    assert_stops_with(
        &errors("\\parshape 99999999 \n"),
        "TeX capacity exceeded, sorry [main memory size=5000000]",
    );
}

#[test]
fn aftergroup_tokens_overflow_the_save_stack() {
    assert_stops_with(
        &errors("{\\def\\a{\\aftergroup x\\a}\\a}\n"),
        "TeX capacity exceeded, sorry [save size=200000]",
    );
}

#[test]
fn group_nesting_is_limited_to_255_levels() {
    assert_stops_with(
        &errors("\\def\\a{\\begingroup\\a}\\a\n"),
        "TeX capacity exceeded, sorry [grouping levels=255]",
    );
    // Math groups count too ($ + 8000 braces), and so do `\frac` arguments.
    let braces = format!("${}x{}$\n", "{".repeat(8000), "}".repeat(8000));
    assert_stops_with(&errors(&braces), "TeX capacity exceeded, sorry [grouping levels=255]");
    let fracs = format!(
        "\\documentclass{{article}}\\begin{{document}}${}x{}$\\end{{document}}\n",
        "\\frac{".repeat(8000),
        "}{y}".repeat(8000)
    );
    assert_stops_with(&errors(&fracs), "TeX capacity exceeded, sorry [grouping levels=255]");
}

#[test]
fn nested_expansion_is_limited_to_expand_depth() {
    let numbers = format!("\\count1={} 5\n", "\\number".repeat(20_000));
    assert_stops_with(&errors(&numbers), "TeX capacity exceeded, sorry [expansion depth=10000]");
    let afters = format!("{}\\relax\\relax\n", "\\expandafter".repeat(80_000));
    assert_stops_with(&errors(&afters), "TeX capacity exceeded, sorry [expansion depth=10000]");
    assert_stops_with(
        &errors("\\def\\a{\\csname\\a}\\a\n"),
        "TeX capacity exceeded, sorry [expansion depth=10000]",
    );
}

#[test]
fn deep_expressions_stop_before_the_native_stack_overflows() {
    // TeX keeps parentheses on an explicit stack (pdfTeX §1783): 400000 levels work.
    let parens = format!(
        "\\count1=\\numexpr{}1{}\\relax\n",
        "(".repeat(400_000),
        ")".repeat(400_000)
    );
    assert!(errors(&parens).is_empty());
    // Nested `\numexpr`s count as expansion depth (pdfTeX §1782).
    let nested = format!("\\count1={} 1{}\n", "\\numexpr".repeat(20_000), "\\relax".repeat(20_000));
    assert_stops_with(&errors(&nested), "TeX capacity exceeded, sorry [expansion depth=10000]");
    // A thread with the default 8 MiB stack is protected by the default limits: the native
    // stack guard stops the recursion before TeX's expansion depth is reached.
    let numbers = format!("\\count1={} 5\n", "\\number".repeat(20_000));
    let small = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let vfs = MemoryVfs::new();
            let mut engine = IncrementalEngine::new(&vfs);
            let upd = engine.compile_cold(numbers.as_bytes(), &vfs);
            upd.diagnostics
                .iter()
                .map(|d| d.message.clone())
                .collect::<Vec<_>>()
        })
        .expect("spawn")
        .join()
        .expect("must not crash");
    assert_stops_with(&small, "TeX capacity exceeded, sorry [native stack size=6291456]");
}

#[test]
fn self_inclusion_exhausts_text_input_levels() {
    let errs = errors_with(
        &[("self.tex", String::from("\\input self\n"))],
        "\\input self\n".into(),
        tex_limits(),
    );
    assert_stops_with(&errs, "TeX capacity exceeded, sorry [text input levels=15]");
}
