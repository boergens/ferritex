use ferritex_core::{FontStyle, LinkTarget};
use ferritex_layout::{IncrementalEngine, LayoutElement};
use ferritex_vfs::MemoryVfs;

fn collect_page_text(engine: &IncrementalEngine) -> String {
    engine
        .pages()
        .iter()
        .flat_map(|p| p.elements.iter())
        .filter_map(|el| match el {
            LayoutElement::GlyphRun { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn numeric_natbib_and_revtex_bibitem_suppress_raw_metadata_and_resolve_cites() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass[prb,aps,twocolumn]{revtex4-1}
\usepackage{hyperref}
\begin{document}
\section{Introduction}
We cite \cite{abadi15} out of bibliography order, range \cite{lieb61,abadi15,haldane83},
parenthetical \citep{lieb61}, textual \citet{lieb61}, short author \citeauthor{lieb61},
full authors \citeauthor*{lieb61}, year \citeyear{lieb61}, and inline Ref.~\onlinecite{haldane83}.

\begin{thebibliography}{84}
\bibitem [{\citenamefont {Lieb}\ \emph {et~al.}(1961)\citenamefont {Lieb},
  \citenamefont {Schultz},\ and\ \citenamefont {Mattis}}]{lieb61}%
  E.~Lieb, T.~Schultz, and D.~Mattis, Annals of Physics \textbf{16}, 407 (1961)
  with extra prose so this bibliography entry wraps cleanly onto continuation lines.
\bibitem [Abadi et~al.(2015)Abadi, Agarwal, Barham, Brevdo, Chen, Citro,
  Corrado, Davis, Dean, Devin, Ghemawat, Goodfellow, Harp, Irving, Isard, Jia,
  Kaiser, Kudlur, Levenberg, and Zheng]{abadi15}%
  M.~Abadi et~al., TensorFlow: Large-scale machine learning on heterogeneous systems (2015).
\bibitem [{\citenamefont {Haldane}(1983{\natexlab{a}})}]{haldane83}%
  F.~D.~M. Haldane, Phys. Lett. \textbf{93A}, 464 (1983{\natexlab{a}}).
\bibitem [Allain()]{wired}%
  R.~Allain, Wired Science Blog.
\end{thebibliography}
\end{document}
"#;

    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(src, &vfs);
    let errs: Vec<_> = upd
        .diagnostics
        .iter()
        .filter(|d| d.severity == ferritex_vm::Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    assert_eq!(
        engine.pages().len(),
        1,
        "2-column revtex bibliography with 4 entries must fit on 1 page, got {}",
        engine.pages().len()
    );

    let text = collect_page_text(&engine);
    // Out-of-order `\cite{abadi15}` resolves to bibliography item `[2]`; 3-item consecutive run compresses to `1–3`.
    assert!(text.contains("[2]"), "expected [2] citation in: {text}");
    assert!(
        text.contains("[1\u{2013}3]"),
        "expected compressed [1–3] range in: {text}"
    );
    assert!(
        text.contains("Lieb et al. [1]"),
        "expected numeric \\citet output 'Lieb et al. [1]' in: {text}"
    );
    assert!(
        text.contains("Lieb, Schultz, and Mattis"),
        "expected \\citeauthor* full list in: {text}"
    );
    assert!(text.contains("Ref. 3"), "expected bare \\onlinecite number in: {text}");
    assert!(
        text.contains("(1983)."),
        "numeric mode must strip \\natexlab suffix in bibliography year: {text}"
    );
    // Raw `[Short(Year)Long]` bracketed label must NEVER leak into body or bibliography!
    assert!(
        !text.contains("Lieb et al.(1961)"),
        "raw natbib metadata leaked: {text}"
    );
    assert!(
        !text.contains("Abadi et al.(2015)"),
        "raw 20-author natbib metadata leaked: {text}"
    );
    assert!(
        !text.contains("[Allain()]"),
        "empty-year natbib metadata leaked: {text}"
    );
}

#[test]
fn authoryear_natbib_bibitem_uses_bibhang_without_bracket_prefix() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass[10pt]{article}
\usepackage{natbib}
\setlength{\bibhang}{15pt}
\begin{document}
Textual \citet{devlin19} and parenthetical \citep{devlin19,lai20a} with
author \citeauthor{devlin19} and year \citeyear{lai20a}.

\begin{thebibliography}{31}
\bibitem[{Devlin et~al.(2019)Devlin, Chang, Lee, and Toutanova}]{devlin19}
Jacob Devlin, Ming-Wei Chang, Kenton Lee, and Kristina Toutanova. 2019.
Pre-training of deep bidirectional transformers for language understanding in natural language processing benchmarks.
\bibitem[{Lai et~al.(2020{\natexlab{a}})Lai, Dernoncourt, and Nguyen}]{lai20a}
Viet Dac Lai, Franck Dernoncourt, and Thien Huu Nguyen. 2020a. Event detection.
\end{thebibliography}
\end{document}
"#;

    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(src, &vfs);
    let errs: Vec<_> = upd
        .diagnostics
        .iter()
        .filter(|d| d.severity == ferritex_vm::Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    assert_eq!(engine.pages().len(), 1);

    let text = collect_page_text(&engine);
    assert!(
        text.contains("Devlin et al. (2019)"),
        "expected author-year \\citet in: {text}"
    );
    assert!(
        text.contains("(Devlin et al., 2019; Lai et al., 2020a)"),
        "expected author-year \\citep in: {text}"
    );
    // Author-year bibliography must NOT print `[1]` or `[Devlin et al.(2019)...]`.
    assert!(
        !text.contains("[1]") && !text.contains("[2]"),
        "author-year bibliography must not print numeric markers: {text}"
    );
    assert!(
        !text.contains("Devlin et al.(2019)"),
        "author-year bibliography must not print raw [Short(Year)Long]: {text}"
    );

    // Check first line vs continuation line x-offset for the wrapped Devlin bibliography item:
    // continuation line must be indented by `\bibhang = 15pt` relative to line 1 (`Jacob`).
    let page = &engine.pages()[0];
    let jacob_x = page
        .elements
        .iter()
        .find_map(|el| match el {
            LayoutElement::GlyphRun { x, text, .. } if text.starts_with("Jacob") => Some(x.to_pt_f64()),
            _ => None,
        })
        .expect("missing 'Jacob' glyph run on bibliography line 1");
    let bench_line_min_x = page
        .elements
        .iter()
        .filter_map(|el| match el {
            LayoutElement::GlyphRun {
                x, baseline_y, text, ..
            } if text.contains("benchmarks") || text.contains("understanding") => {
                Some((*baseline_y, x.to_pt_f64()))
            }
            _ => None,
        })
        .next()
        .map(|(by, _)| {
            page.elements
                .iter()
                .filter_map(|el| match el {
                    LayoutElement::GlyphRun { x, baseline_y, .. } if *baseline_y == by => {
                        Some(x.to_pt_f64())
                    }
                    _ => None,
                })
                .fold(f64::INFINITY, f64::min)
        })
        .expect("missing wrapped continuation line in bibliography");
    let hang_delta = bench_line_min_x - jacob_x;
    assert!(
        (hang_delta - 15.0).abs() < 1.0,
        "expected \\bibhang = 15pt hanging indent, got {hang_delta:.2}pt (line1={jacob_x:.2}, cont={bench_line_min_x:.2})"
    );
}

#[test]
fn manual_bibitem_labels_render_visibly_and_clamp_oversized_hanging_indent() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass[10pt,twocolumn]{article}
\begin{document}
Manual citations: \cite{knuth84} and \cite{oversized}.

\begin{thebibliography}{99}
\bibitem[Knuth84]{knuth84}
Donald E. Knuth, \textit{The TeXbook}, Addison-Wesley, Reading, MA, 1984, wrapping onto a second line in narrow two-column layout.
\bibitem[OversizedManualBibliographyLabelWithoutNatbibYearPattern2026]{oversized}
Author One and Author Two, A long manual bibliography label must never push the hanging indent near or past column width, 2026.
\end{thebibliography}
\end{document}
"#;

    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(src, &vfs);
    let errs: Vec<_> = upd
        .diagnostics
        .iter()
        .filter(|d| d.severity == ferritex_vm::Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");
    assert_eq!(
        engine.pages().len(),
        1,
        "oversized manual label must not blow up into blank/1-word pages"
    );

    let text = collect_page_text(&engine);
    assert!(text.contains("[Knuth84]"), "missing manual [Knuth84] in: {text}");
    assert!(
        text.contains("[OversizedManualBibliographyLabelWithoutNatbibYearPattern2026]"),
        "missing oversized manual label in: {text}"
    );

    // Every glyph run on the page must have positive X (`x >= 0`), never pushed off-page left!
    for el in &engine.pages()[0].elements {
        if let LayoutElement::GlyphRun { x, text, .. } = el {
            assert!(
                x.to_pt_f64() >= 0.0,
                "glyph '{text}' placed at negative x = {:.2}pt",
                x.to_pt_f64()
            );
        }
    }
}

#[test]
fn aps_revtex_bibinfo_bibfield_and_doibase_href_never_leak_field_names() {
    let vfs = MemoryVfs::new();
    let make_doc = |word: &str| {
        format!(
            r#"\documentclass[prb,aps,twocolumn]{{revtex4-1}}
\usepackage[colorlinks=true,urlcolor=blue]{{hyperref}}
\begin{{document}}
Body {word} text citing \cite{{Jacobs76:14,Standalone20}}.
Standalone macro check: \bibinfo{{journal}}{{Phys. Rev. X}} \bibfield{{volume}}{{\textbf{{12}}}}.

\begin{{thebibliography}}{{2}}%
\makeatletter
\providecommand \natexlab [1]{{#1}}%
\providecommand \bibnamefont  [1]{{#1}}%
\providecommand \bibfnamefont [1]{{#1}}%
\providecommand \citenamefont [1]{{#1}}%
\providecommand \href@noop [0]{{\@secondoftwo}}%
\providecommand \doibase [0]{{http://dx.doi.org/}}%
\providecommand \bibinfo  [0]{{\@secondoftwo}}%
\providecommand \bibfield  [0]{{\@secondoftwo}}%
\providecommand \BibitemOpen [0]{{}}%
\providecommand \bibitemStop [0]{{}}%
\providecommand \bibitemNoStop [0]{{.\EOS\space}}%
\providecommand \EOS [0]{{\spacefactor3000\relax}}%
\providecommand \BibitemShut  [1]{{\csname bibitem#1\endcsname}}%
\makeatother
\bibitem [{{\citenamefont {{Jacobs}}\ \emph {{et~al.}}(1976)\citenamefont {{Jacobs}},
  \citenamefont {{Bray}},\ and\ \citenamefont {{Bonner}}}}]{{Jacobs76:14}}%
  \BibitemOpen
  \bibfield  {{author}} {{\bibinfo {{author}} {{\bibfnamefont {{I.~S.}}\ \bibnamefont
  {{Jacobs}}}}, \bibinfo {{author}} {{\bibfnamefont {{J.~W.}}\ \bibnamefont {{Bray}}}}, \
  and\ \bibinfo {{author}} {{\bibfnamefont {{J.~C.}}\ \bibnamefont {{Bonner}}}},\ }}\href
  {{\doibase 10.1103/PhysRevB.14.3036}} {{\bibfield  {{journal}} {{\bibinfo  {{journal}}
  {{Phys. Rev. B}}\ }}\textbf {{\bibinfo {{volume}} {{14}}}},\ \bibinfo {{pages}} {{3036}}
  (\bibinfo {{year}} {{1976}})}}\BibitemShut {{NoStop}}%
\bibitem [Standalone(2020)]{{Standalone20}}%
  \bibinfo{{author}}{{A. Researcher}}, \bibinfo{{journal}}{{Nature}} \textbf{{\bibinfo{{volume}}{{580}}}},
  \bibinfo{{pages}}{{100}} (\bibinfo{{year}}{{2020}}).
\end{{thebibliography}}%
\end{{document}}
"#
        )
    };

    let v1 = make_doc("initial");
    let v2 = make_doc("revised");

    let mut engine = IncrementalEngine::new(&vfs);
    let upd = engine.compile_cold(v1.as_bytes(), &vfs);
    let errs: Vec<_> = upd
        .diagnostics
        .iter()
        .filter(|d| d.severity == ferritex_vm::Severity::Error)
        .collect();
    assert!(errs.is_empty(), "unexpected errors: {errs:?}");

    let text = collect_page_text(&engine);
    assert!(text.contains("Phys. Rev. B"), "missing journal name in: {text}");
    assert!(text.contains("3036"), "missing pages in: {text}");
    assert!(text.contains("(1976)"), "missing year in: {text}");
    assert!(text.contains("Phys. Rev. X"), "missing standalone bibinfo in: {text}");

    for forbidden in ["journal", "volume", "pages", "author", "(year"] {
        assert!(
            !text.to_ascii_lowercase().contains(forbidden),
            "APS field tag '{forbidden}' leaked into rendered PDF text: {text}"
        );
    }

    let page = &engine.pages()[0];
    // Volume `14` inside `\href{...}{\textbf{\bibinfo{volume}{14}}}` must retain Bold styling!
    let has_bold_vol = page.elements.iter().any(|el| {
        matches!(
            el,
            LayoutElement::GlyphRun { text, font, .. }
                if text.contains("14") && font.style == FontStyle::Bold
        )
    });
    assert!(has_bold_vol, "expected bold volume '14' inside \\href");

    // `\href{\doibase 10.1103/PhysRevB.14.3036}{...}` must resolve `\doibase` in link target!
    let has_doi_link = page.elements.iter().any(|el| {
        matches!(
            el,
            LayoutElement::LinkAnnotation {
                target: LinkTarget::ExternalUrl(u),
                ..
            } if u == "http://dx.doi.org/10.1103/PhysRevB.14.3036"
        )
    });
    assert!(has_doi_link, "expected resolved DOI external URL annotation");

    // Incremental recompile must match cold compile page-for-page!
    let _ = engine.compile_incremental(v2.as_bytes(), &vfs);
    let mut oracle = IncrementalEngine::new(&vfs);
    oracle.compile_cold(v2.as_bytes(), &vfs);
    assert_eq!(engine.pages().len(), oracle.pages().len());
    for (a, b) in engine.pages().iter().zip(oracle.pages().iter()) {
        assert_eq!(a.content_hash, b.content_hash);
    }
}
