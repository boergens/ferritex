//! Strict differential verification that checkpoint-sharded multi-core Pass 2
//! (`compile_cold_with_parallel(..., true)`) produces 100% bit-for-bit identical output
//! (`ShippedPage`s, `LayoutElement`s, `SourceSpan`s, `diagnostics`, `approximation_count`,
//! `transcript`, and `CheckpointTimeline` for subsequent incremental edits) to single-threaded
//! serial Pass 2 (`compile_cold_serial`).

use ferritex_layout::IncrementalEngine;
use ferritex_vfs::MemoryVfs;

/// Build a 160+ page multi-section paper exercising:
/// - Forward & backward `\ref`, `\eqref`, `\Cref`, `\pageref`, and `\cite`
/// - Long custom `\bibitem[...]` and multi-level theorem/subsection labels (`??` -> 25+ chars)
///   specifically placed near page/shard boundaries to force line-break and page-break shifts
///   across shard boundaries during Pass 2 (testing both the O(1) fast-path stitch and the
///   early-cutoff repair path, plus shifted `\label` page numbers read by `\pageref`!).
/// - Equations, `align`, `tabular`, `[t]`/`[b]`/`[h]` floats, footnotes, TikZ diagrams, and
///   preamble macros (`\newcommand`).
fn build_160_page_torture_document(shift_across_shards: bool) -> String {
    let mut doc = String::with_capacity(420_000);
    doc.push_str(
        r#"\documentclass[10pt]{article}
\usepackage{amsmath,amsthm,hyperref,cleveref,tikz}
\newtheorem{theorem}{Theorem}[section]
\newcommand{\R}{\mathbf{R}}
\newcommand{\Hilb}{\mathcal{H}}
\newcommand{\ip}[2]{\langle #1, #2 \rangle}
\title{Deterministic Multi-Core Typesetting of Large Cross-Referenced Scientific Monographs}
\author{A. Parallel \quad B. Checkpoint \quad C. Cutoff}
\date{December 2026}
\begin{document}
\maketitle
\begin{abstract}
We verify bit-exact equivalence between serial two-pass compilation and checkpoint-sharded parallel Pass-2 typesetting across forward references (\ref{sec:s85}, \Cref{thm:t70}, page~\pageref{sec:s110}) and bibliography citations \cite{knuth1984tex,plass1981optimal,lamport1994latex}.
\end{abstract}
"#,
    );

    let total_sections = 185usize;
    for sec in 1..=total_sections {
        doc.push_str(&format!(
            "\\section{{Spectral Convergence Analysis for Stage {sec}}}\\label{{sec:s{sec}}}\n"
        ));

        let fwd_sec = ((sec * 7 + 29) % total_sections) + 1;
        let bwd_sec = if sec > 3 { sec - 3 } else { total_sections };
        let fwd_eq = ((sec * 5 + 17) % total_sections) + 1;

        // When `shift_across_shards` is enabled, pack tight multi-citation & cleveref strings
        // that expand from `[?]` / `??` in Pass 1 into ~80 characters in Pass 2 so line breaks
        // and page breaks actively shift across shard boundaries!
        if shift_across_shards && sec % 4 == 1 {
            doc.push_str(&format!(
                "Cross-boundary stress paragraph at stage {sec}: compare \\Cref{{sec:s{fwd_sec},sec:s{bwd_sec},thm:t{fwd_sec}}} \
on pages~\\pageref{{sec:s{fwd_sec}}} and~\\pageref{{sec:s{bwd_sec}}} with \\cite{{knuth1984tex,plass1981optimal,lamport1994latex}} \
and \\cite{{knuth1984tex,lamport1994latex}} and equation~\\eqref{{eq:e{fwd_eq}}} under tight horizontal measure so resolved labels \
wrap onto an additional line and perturb the surrounding page break.\n\n"
            ));
        }

        doc.push_str(&format!(
            "\\begin{{theorem}}\\label{{thm:t{sec}}}\n\
For every bounded operator $T_{{{sec}}} : \\Hilb \\to \\Hilb$ discussed in Section~\\ref{{sec:s{fwd_sec}}} \
(see page~\\pageref{{sec:s{bwd_sec}}}), the iterate sequence satisfies $\\ip{{T_{{{sec}}} u}}{{u}} \\leq (1 - 1/{sec})\\|u\\|^2$.\n\
\\end{{theorem}}\n\n"
        ));

        for p in 1..=5 {
            doc.push_str(&format!(
                "Paragraph {sec}.{p} investigates how optimal Knuth--Plass demerit minimization over $\\R^{{{sec}}}$ \
couples with copy-on-write equivalence-table pages when resolving forward reference~\\ref{{sec:s{fwd_sec}}} \
and equation~\\eqref{{eq:e{fwd_eq}}} \\cite{{knuth1984tex,plass1981optimal}}"
            ));
            if p == 2 && sec % 5 == 0 {
                doc.push_str(&format!(
                    "\\footnote{{Footnote at {sec}.{p} referencing Theorem~\\ref{{thm:t{bwd_sec}}} on page~\\pageref{{thm:t{bwd_sec}}}.}}"
                ));
            }
            doc.push_str(
                ". Because hash-verified state fingerprints capture every active register, catcode, box dimension, \
and carryover vertical list item, independent worker threads converge deterministically after any localized perturbation.\n\n",
            );
        }

        doc.push_str(&format!(
            "\\begin{{equation}}\\label{{eq:e{sec}}}\n\
\\mathcal{{E}}_{{{sec}}}(\\theta) = \\sum_{{k=1}}^{{n}} \\frac{{\\alpha_k \\|\\nabla f_k(\\theta)\\|^2}}{{1 + \\beta_k k}} + \\frac{{1}}{{\\sqrt{{{sec} + 1}}}}\n\
\\end{{equation}}\n\n"
        ));

        if sec % 6 == 0 {
            doc.push_str(&format!(
                "\\begin{{table}}[t]\n\\centering\n\
\\begin{{tabular}}{{lrr}}\n\\hline\nStage & Ref Sec & Page \\\\\n\\hline\n\
Current {sec} & \\ref{{sec:s{fwd_sec}}} & \\pageref{{sec:s{fwd_sec}}} \\\\\n\\hline\n\
\\end{{tabular}}\n\
\\caption{{Summary metrics at stage {sec} (cf.~Section~\\ref{{sec:s{bwd_sec}}}).}}\\label{{tab:tb{sec}}}\n\
\\end{{table}}\n\n"
            ));
        }

        if sec % 9 == 0 {
            doc.push_str(&format!(
                "\\begin{{figure}}[t]\n\\centering\n\
\\begin{{tikzpicture}}\n\\draw[thick,->] (0,0) -- (2.4,0.8);\n\\draw (0,0) rectangle (2.4,0.8);\n\\end{{tikzpicture}}\n\
\\caption{{ Flow diagram for stage {sec}. }}\\label{{fig:fg{sec}}}\n\
\\end{{figure}}\n\n"
            ));
        }

        // Plant occasional \newpage anchors in one half of the document and continuous flow in the
        // other half so both immediate cutoff and multi-page propagation are exercised!
        if shift_across_shards && sec == 52 {
            doc.push_str("\\newpage\n");
        }
    }

    if shift_across_shards {
        doc.push_str(
            r#"\begin{thebibliography}{99}
\bibitem[Knuth1984TeXbook]{knuth1984tex} Donald E. Knuth. \textit{The TeXbook}, Computers \& Typesetting Vol.~A, 1984.
\bibitem[PlassKnuth1981LineBreaking]{plass1981optimal} Michael F. Plass and Donald E. Knuth. Breaking paragraphs into lines, 1981.
\bibitem[Lamport1994LaTeX2eGuide]{lamport1994latex} Leslie Lamport. \textit{LaTeX: A Document Preparation System}, 2nd ed., 1994.
\end{thebibliography}
\end{document}
"#,
        );
    } else {
        doc.push_str(
            r#"\begin{thebibliography}{99}
\bibitem{knuth1984tex} Donald E. Knuth. \textit{The TeXbook}, Computers \& Typesetting Vol.~A, 1984.
\bibitem{plass1981optimal} Michael F. Plass and Donald E. Knuth. Breaking paragraphs into lines, 1981.
\bibitem{lamport1994latex} Leslie Lamport. \textit{LaTeX: A Document Preparation System}, 2nd ed., 1994.
\end{thebibliography}
\end{document}
"#,
        );
    }
    doc
}

fn assert_engines_identical(
    label: &str,
    par_engine: &IncrementalEngine,
    par_upd: &ferritex_layout::IncrementalUpdate,
    ser_engine: &IncrementalEngine,
    ser_upd: &ferritex_layout::IncrementalUpdate,
) {
    assert_eq!(
        par_engine.pages().len(),
        ser_engine.pages().len(),
        "{label}: page count mismatch (parallel={} vs serial={})",
        par_engine.pages().len(),
        ser_engine.pages().len()
    );
    for (i, (pa, pb)) in par_engine
        .pages()
        .iter()
        .zip(ser_engine.pages().iter())
        .enumerate()
    {
        assert_eq!(
            pa.content_hash,
            pb.content_hash,
            "{label}: content_hash mismatch on page {}",
            i + 1
        );
        assert_eq!(
            pa,
            pb,
            "{label}: full ShippedPage (including LayoutElements/SourceSpans/Outlines) mismatch on page {}",
            i + 1
        );
    }

    let diag_tuples = |ds: &[ferritex_vm::VmDiagnostic]| {
        ds.iter()
            .map(|d| (d.severity, d.message.clone(), d.file.clone(), d.span))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        diag_tuples(&par_upd.diagnostics),
        diag_tuples(&ser_upd.diagnostics),
        "{label}: diagnostics mismatch"
    );
    assert_eq!(
        par_upd.approximation_count, ser_upd.approximation_count,
        "{label}: approximation_count mismatch"
    );
    assert_eq!(
        par_upd.transcript.terminal(),
        ser_upd.transcript.terminal(),
        "{label}: transcript terminal mismatch"
    );
    assert_eq!(
        par_upd.transcript.log(),
        ser_upd.transcript.log(),
        "{label}: transcript log mismatch"
    );

    let par_cps = par_engine.timeline.checkpoints();
    let ser_cps = ser_engine.timeline.checkpoints();
    assert_eq!(
        par_cps.len(),
        ser_cps.len(),
        "{label}: checkpoint timeline length mismatch"
    );
    for (i, (ca, cb)) in par_cps.iter().zip(ser_cps.iter()).enumerate() {
        assert_eq!(
            (ca.after_page, ca.safe_resume_byte_offset, ca.line, ca.state_hash),
            (cb.after_page, cb.safe_resume_byte_offset, cb.line, cb.state_hash),
            "{label}: checkpoint {i} mismatch"
        );
    }
}

#[test]
fn parallel_pass2_matches_serial_bit_for_bit_on_160_page_documents() {
    let vfs = MemoryVfs::new();

    for (label, shift_across_shards) in [
        ("steady-160p", false),
        ("boundary-shifting-refs-160p", true),
    ] {
        let doc = build_160_page_torture_document(shift_across_shards);
        let bytes = doc.as_bytes();

        let mut par_engine = IncrementalEngine::new(&vfs);
        let par_upd = par_engine.compile_cold_with_parallel(bytes, &vfs, true);

        let mut ser_engine = IncrementalEngine::new(&vfs);
        let ser_upd = ser_engine.compile_cold_serial(bytes, &vfs);

        assert!(
            par_engine.pages().len() >= 160,
            "{label}: expected >= 160 pages, got {}",
            par_engine.pages().len()
        );
        eprintln!(
            "[{label}] {} pages: parallel={:.2} ms vs serial={:.2} ms ({:.2}x)",
            par_engine.pages().len(),
            par_upd.stats.timings.total_compile_us as f64 / 1000.0,
            ser_upd.stats.timings.total_compile_us as f64 / 1000.0,
            (ser_upd.stats.timings.total_compile_us as f64)
                / (par_upd.stats.timings.total_compile_us.max(1) as f64),
        );
        assert_engines_identical(label, &par_engine, &par_upd, &ser_engine, &ser_upd);

        // Also verify that subsequent incremental edits on top of the parallel-compiled engine
        // produce the exact same pages as on top of the serial-compiled engine!
        let edited = doc.replacen(
            "Stage 60}\\label{sec:s60}\n",
            "Stage 60}\\label{sec:s60}\n\\vspace{6mm}\nInserted incremental sentence with math $x^2 + y^2 = z^2$.\n\n",
            1,
        );
        assert_ne!(edited.len(), doc.len());
        let par_inc = par_engine.compile_incremental(edited.as_bytes(), &vfs);
        let ser_inc = ser_engine.compile_incremental(edited.as_bytes(), &vfs);
        assert!(par_inc.stats.was_incremental);
        assert_engines_identical(
            &format!("{label}-incremental-followup"),
            &par_engine,
            &par_inc,
            &ser_engine,
            &ser_inc,
        );
    }
}

#[test]
fn parallel_pass2_page_delta_relocation_and_mid_shard_cutoff_match_serial_bit_for_bit() {
    let vfs = MemoryVfs::new();

    // Case 1: `page_delta != 0` O(1) relocation across shards (no `\pageref` in initial source,
    // heavy custom `\bibitem[...]` citations in sections 1..=32 add multiple pages in Pass 2 so
    // every downstream shard `w >= 2` starts at a shifted `after_page` and exercises O(1) page +
    // checkpoint + `label_pages` relocation!). Then an incremental edit inserts `\pageref` to
    // prove `self.label_pages` was relocated identically!
    {
        let mut doc = String::with_capacity(380_000);
        doc.push_str(
            "\\documentclass[10pt]{article}\n\\usepackage{amsmath,hyperref,cleveref}\n\\begin{document}\n",
        );
        let total_sections = 330usize;
        for sec in 1..=total_sections {
            let fwd = ((sec * 11 + 19) % total_sections) + 1;
            doc.push_str(&format!(
                "\\section{{Relocation Verification Stage {sec}}}\\label{{sec:r{sec}}}\n"
            ));
            if sec <= 32 {
                for k in 1..=7 {
                    doc.push_str(&format!(
                        "Early expansion block {sec}.{k}: see \\cite{{alphaLongKeyOne2026,betaLongKeyTwo2026,gammaLongKeyThree2026,deltaLongKeyFour2026}} \
and \\cite{{alphaLongKeyOne2026,gammaLongKeyThree2026,deltaLongKeyFour2026}} for Section~\\ref{{sec:r{fwd}}} \
and \\Cref{{sec:r{fwd},eq:re{fwd}}} under multi-line expansion pressure.\n\n"
                    ));
                }
            } else {
                for k in 1..=5 {
                    doc.push_str(&format!(
                        "Steady downstream paragraph {sec}.{k} referencing Section~\\ref{{sec:r{fwd}}} and equation~\\eqref{{eq:re{sec}}} \
with identical local line breaks once cross-references resolve across copy-on-write checkpoints.\n\n"
                    ));
                }
            }
            doc.push_str(&format!(
                "\\begin{{equation}}\\label{{eq:re{sec}}} E_{{{sec}}} = \\sum_{{j=1}}^{{m}} x_j^2 + {sec} \\end{{equation}}\n\n"
            ));
        }
        doc.push_str(
            "\\begin{thebibliography}{99}\n\
\\bibitem[AlphaEtAl2026VeryLongCitationLabelA]{alphaLongKeyOne2026} Alpha et al., 2026.\n\
\\bibitem[BetaEtAl2026VeryLongCitationLabelB]{betaLongKeyTwo2026} Beta et al., 2026.\n\
\\bibitem[GammaEtAl2026VeryLongCitationLabelC]{gammaLongKeyThree2026} Gamma et al., 2026.\n\
\\bibitem[DeltaEtAl2026VeryLongCitationLabelD]{deltaLongKeyFour2026} Delta et al., 2026.\n\
\\end{thebibliography}\n\\end{document}\n",
        );

        let mut par_engine = IncrementalEngine::new(&vfs);
        let par_upd = par_engine.compile_cold_with_parallel(doc.as_bytes(), &vfs, true);
        let mut ser_engine = IncrementalEngine::new(&vfs);
        let ser_upd = ser_engine.compile_cold_serial(doc.as_bytes(), &vfs);

        assert!(
            par_engine.pages().len() >= 160,
            "page-delta-relocation: expected >= 160 pages, got {}",
            par_engine.pages().len()
        );
        eprintln!(
            "[page-delta-relocation] {} pages: parallel={:.2} ms vs serial={:.2} ms ({:.2}x)",
            par_engine.pages().len(),
            par_upd.stats.timings.total_compile_us as f64 / 1000.0,
            ser_upd.stats.timings.total_compile_us as f64 / 1000.0,
            (ser_upd.stats.timings.total_compile_us as f64)
                / (par_upd.stats.timings.total_compile_us.max(1) as f64),
        );
        assert_engines_identical(
            "page-delta-relocation",
            &par_engine,
            &par_upd,
            &ser_engine,
            &ser_upd,
        );

        // Insert a `\pageref` to a late section whose page shifted by `page_delta` during Pass 2!
        let edited = doc.replacen(
            "Steady downstream paragraph 120.1",
            "Steady downstream paragraph 120.1 (late page~\\pageref{sec:r175})",
            1,
        );
        let par_inc = par_engine.compile_incremental(edited.as_bytes(), &vfs);
        let ser_inc = ser_engine.compile_incremental(edited.as_bytes(), &vfs);
        assert_engines_identical(
            "page-delta-relocation-pageref-edit",
            &par_engine,
            &par_inc,
            &ser_engine,
            &ser_inc,
        );
    }

    // Case 2: Localized cross-shard shift with `\pageref` and duplicate `\label` keys, forcing
    // mid-shard early cutoff in one shard followed by O(1) fast-path splicing of remaining shards!
    {
        let mut doc = String::with_capacity(360_000);
        doc.push_str(
            "\\documentclass[10pt]{article}\n\\usepackage{amsmath,hyperref}\n\\begin{document}\n",
        );
        let total_sections = 330usize;
        for sec in 1..=total_sections {
            doc.push_str(&format!(
                "\\section{{Localized Cutoff Stage {sec}}}\\label{{sec:c{sec}}}\n"
            ));
            // Exercise duplicate `\label` keys across shards just like real multi-chapter papers!
            if sec == 20 || sec == 110 {
                doc.push_str("\\label{sec:shared-dup}\n");
            }
            if (54..=60).contains(&sec) {
                for k in 1..=6 {
                    doc.push_str(&format!(
                        "Boundary-crossing burst {sec}.{k}: \\cite{{longKeyA,longKeyB,longKeyC}} and \\cite{{longKeyA,longKeyB,longKeyC}} \
on page~\\pageref{{sec:c10}} (dup~\\ref{{sec:shared-dup}}) wraps across shard boundary.\n\n"
                    ));
                }
            } else {
                for k in 1..=5 {
                    doc.push_str(&format!(
                        "Regular paragraph {sec}.{k} citing Section~\\ref{{sec:c10}} on page~\\pageref{{sec:c10}} \
with duplicate ref~\\ref{{sec:shared-dup}} across multi-line Knuth--Plass paragraph breaking and copy-on-write state hashing \
so each shard spans roughly ten full pages of dense cross-referenced prose and display equations.\n\n"
                    ));
                }
            }
            if sec == 72 {
                doc.push_str("\\newpage\n");
            }
        }
        doc.push_str(
            "\\begin{thebibliography}{99}\n\
\\bibitem[LongKeyAuthorOne2026Monograph]{longKeyA} Author One, 2026.\n\
\\bibitem[LongKeyAuthorTwo2026Monograph]{longKeyB} Author Two, 2026.\n\
\\bibitem[LongKeyAuthorThree2026Monograph]{longKeyC} Author Three, 2026.\n\
\\end{thebibliography}\n\\end{document}\n",
        );

        let mut par_engine = IncrementalEngine::new(&vfs);
        let par_upd = par_engine.compile_cold_with_parallel(doc.as_bytes(), &vfs, true);
        let mut ser_engine = IncrementalEngine::new(&vfs);
        let ser_upd = ser_engine.compile_cold_serial(doc.as_bytes(), &vfs);

        assert!(
            par_engine.pages().len() >= 150,
            "localized-mid-shard-cutoff: expected >= 150 pages, got {}",
            par_engine.pages().len()
        );
        eprintln!(
            "[localized-mid-shard-cutoff] {} pages: parallel={:.2} ms vs serial={:.2} ms ({:.2}x)",
            par_engine.pages().len(),
            par_upd.stats.timings.total_compile_us as f64 / 1000.0,
            ser_upd.stats.timings.total_compile_us as f64 / 1000.0,
            (ser_upd.stats.timings.total_compile_us as f64)
                / (par_upd.stats.timings.total_compile_us.max(1) as f64),
        );
        assert_engines_identical(
            "localized-mid-shard-cutoff",
            &par_engine,
            &par_upd,
            &ser_engine,
            &ser_upd,
        );
    }
}
