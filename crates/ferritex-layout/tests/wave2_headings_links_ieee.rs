use ferritex_core::{graphics::extract_pdf_page_form, FontStyle, LinkTarget};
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
fn hyperref_defaults_to_black_glyphs_with_borders_and_colorlinks_paints_glyphs() {
    let vfs = MemoryVfs::new();

    // 1) Default `\usepackage{hyperref}`: black text glyphs + colored PDF `/Link` borders.
    let default_src = br#"\documentclass{article}
\usepackage{hyperref}
\begin{document}
\section{Intro}\label{sec:intro}
See Section~\ref{sec:intro}, \cite{k1}, and \url{https://example.org/a/b}.
\begin{thebibliography}{1}
\bibitem{k1} A. Author, 2024.
\end{thebibliography}
\end{document}
"#;
    let mut eng_def = IncrementalEngine::new(&vfs);
    let _ = eng_def.compile_cold(default_src, &vfs);
    let p_def = &eng_def.pages()[0];
    for el in &p_def.elements {
        if let LayoutElement::GlyphRun {
            text, color_rgba, ..
        } = el
        {
            assert_eq!(
                *color_rgba, 0x0000_00ff,
                "default hyperref must keep glyph '{text}' black"
            );
        }
    }
    let has_bordered_link = p_def.elements.iter().any(|el| {
        matches!(
            el,
            LayoutElement::LinkAnnotation {
                border_rgba: Some(_),
                ..
            }
        )
    });
    assert!(
        has_bordered_link,
        "default hyperref must emit PDF link annotations with border color"
    );

    // 2) `\usepackage[colorlinks=true]{hyperref}`: colored link glyphs + borderless annotations.
    let color_src = br#"\documentclass{article}
\usepackage[colorlinks=true]{hyperref}
\begin{document}
\section{Intro}\label{sec:intro}
See Section~\ref{sec:intro}, \cite{k1}, and \url{https://example.org/a/b}.
\begin{thebibliography}{1}
\bibitem{k1} A. Author, 2024.
\end{thebibliography}
\end{document}
"#;
    let mut eng_col = IncrementalEngine::new(&vfs);
    let _ = eng_col.compile_cold(color_src, &vfs);
    let p_col = &eng_col.pages()[0];
    let has_colored_glyph = p_col.elements.iter().any(|el| {
        matches!(
            el,
            LayoutElement::GlyphRun { color_rgba, .. } if *color_rgba != 0x0000_00ff
        )
    });
    assert!(
        has_colored_glyph,
        "colorlinks=true must paint link glyphs in link/cite/url colors"
    );
    let has_any_border = p_col.elements.iter().any(|el| {
        matches!(
            el,
            LayoutElement::LinkAnnotation {
                border_rgba: Some(_),
                ..
            }
        )
    });
    assert!(
        !has_any_border,
        "colorlinks=true must suppress PDF link borders"
    );
}

#[test]
fn rich_math_and_sans_serif_section_headings_preserve_cold_incremental_parity() {
    let vfs = MemoryVfs::new();
    let make_doc = |tag: &str| {
        format!(
            r#"\documentclass{{article}}
\usepackage{{sectsty}}
\allsectionsfont{{\sffamily}}
\newcommand{{\neco}}{{$\textrm{{Ne}}\textnormal{{-}}\textrm{{CO}}_2$}}
\begin{{document}}
\section{{Overview {tag}}}
\subsection{{$\textrm{{N}}_2$ in \neco{{}} mixtures}}
Body paragraph checking $\mathbb{{1}}$ indicator and {tag}.
\end{{document}}
"#
        )
    };
    let v1 = make_doc("alpha");
    let v2 = make_doc("beta");

    let mut inc = IncrementalEngine::new(&vfs);
    let _ = inc.compile_cold(v1.as_bytes(), &vfs);
    let p1 = &inc.pages()[0];
    let txt = collect_page_text(&inc);
    assert!(
        !txt.contains('$'),
        "section heading math must not leak literal dollar signs: {txt}"
    );
    assert!(
        txt.contains("mixtures"),
        "expected trailing heading text in: {txt}"
    );
    assert_eq!(
        p1.outlines.len(),
        2,
        "expected 2 PDF outline entries"
    );
    assert!(
        !p1.outlines[1].title.contains('$'),
        "PDF outline title must strip math shifts: {:?}",
        p1.outlines[1].title
    );

    // Incremental update AND serial vs parallel Pass-2 must match cold compile identically.
    let _ = inc.compile_incremental(v2.as_bytes(), &vfs);
    let mut cold = IncrementalEngine::new(&vfs);
    let _ = cold.compile_cold(v2.as_bytes(), &vfs);
    let mut serial = IncrementalEngine::new(&vfs);
    let _ = serial.compile_cold_serial(v2.as_bytes(), &vfs);
    assert_eq!(inc.pages().len(), cold.pages().len());
    assert_eq!(collect_page_text(&inc), collect_page_text(&cold));
    assert_eq!(collect_page_text(&serial), collect_page_text(&cold));
}

#[test]
fn ieeetran_roman_section_refs_suppress_thanks_marks_and_bold_italic_keywords() {
    let vfs = MemoryVfs::new();
    let src = br#"\documentclass[conference]{IEEEtran}
\title{Sample IEEE Conference Paper}
\author{Marco Pavone$^{1}$\thanks{$^{1}$Dept. of Aeronautics}\thanks{$^{2}$Dept. of CS}}
\begin{document}
\maketitle
\begin{abstract}
Short abstract text.
\end{abstract}
\begin{IEEEkeywords}
estimation, graph clustering.
\end{IEEEkeywords}
\section{Introduction}\label{sec:intro}
\section{Methodology}\label{sec:meth}
\subsection{Subpart}\label{sec:sub}
In Section~\ref{sec:meth} and Section~\ref{sec:sub} we show results.
\end{document}
"#;
    let mut eng = IncrementalEngine::new(&vfs);
    let _ = eng.compile_cold(src, &vfs);
    let txt = collect_page_text(&eng);
    assert!(
        txt.contains("Section II") && txt.contains("Section II-A"),
        "expected Roman section/subsection refs in IEEEtran: {txt}"
    );
    for sym in ['\u{2020}', '\u{2021}', '\u{00a7}'] {
        assert!(
            !txt.contains(sym),
            "IEEEtran \\thanks must not emit automatic footnote symbol {sym:?}: {txt}"
        );
    }
    let has_bold_italic_kw = eng.pages()[0].elements.iter().any(|el| {
        matches!(
            el,
            LayoutElement::GlyphRun { text, font, .. }
                if (text.contains("Index") || text.contains("Terms"))
                    && font.style == FontStyle::BoldItalic
        )
    });
    assert!(
        has_bold_italic_kw,
        "IEEEkeywords 'Index Terms' must render in BoldItalic"
    );

    // Ensure non-hyperref external URLs inside \href still record LinkAnnotation without borders.
    let href_src = br#"\documentclass{article}
\begin{document}
\href{https://example.com/paper}{LinkText}
\end{document}
"#;
    let mut eng_href = IncrementalEngine::new(&vfs);
    let _ = eng_href.compile_cold(href_src, &vfs);
    let has_borderless_url = eng_href.pages()[0].elements.iter().any(|el| {
        matches!(
            el,
            LayoutElement::LinkAnnotation {
                target: LinkTarget::ExternalUrl(u),
                border_rgba: None,
                ..
            } if u == "https://example.com/paper"
        )
    });
    assert!(has_borderless_url);
}

#[test]
fn embedded_pdf_resolves_indirect_stream_length_when_stream_ends_with_cr() {
    // Craft a minimal valid uncompressed PDF stream ending in `\r` (`0x0d`) followed by `\nendstream`
    // and an indirect `/Length 4 0 R` object defined after the stream, matching Cairo PDF 1.5 output.
    let stream_body = b"0 0 120 80 re S\r";
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.5\n");
    pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    pdf.extend_from_slice(
        b"2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n",
    );
    pdf.extend_from_slice(
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80] /Contents 5 0 R >>\nendobj\n",
    );
    pdf.extend_from_slice(b"5 0 obj\n<< /Length 4 0 R >>\nstream\n");
    pdf.extend_from_slice(stream_body);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
    pdf.extend_from_slice(format!("4 0 obj\n{}\nendobj\n%%EOF\n", stream_body.len()).as_bytes());

    let form = extract_pdf_page_form(&pdf).expect("extract PDF page form with indirect /Length");
    assert_eq!(
        form.content_stream, stream_body,
        "indirect /Length must preserve trailing \\r byte of stream payload"
    );
}
