/// Generates a realistic multi-page arXiv-style CS/ML LaTeX paper compatible with BOTH
/// `pdflatex` and `ferritex` for apples-to-apples cold & incremental `\vspace` benchmarking.
pub fn generate_arxiv_benchmark_paper(target_sections: usize, mid_vspace: &str) -> String {
    let mid_sec = (target_sections / 2).max(2);
    let appendix_sec = ((target_sections * 2) / 3).max(mid_sec + 2);
    let mut doc = String::with_capacity(target_sections * 2600 + 2048);

    doc.push_str(
        r#"\documentclass[10pt]{article}
\usepackage{amsmath}
\newcommand{\R}{\mathbf{R}}
\newcommand{\Loss}{\mathcal{L}}
\newcommand{\norm}[1]{\|#1\|}

\title{Sub-10ms Incremental Typesetting of Scientific Manuscripts via Copy-on-Write Virtual Machine Checkpoints}
\author{Evelyn Vance \quad Marcus Chen \quad Priya Subramanian \\ Systems \& Programming Languages Group}
\date{November 2026}

\begin{document}
\maketitle

\begin{abstract}
Modern scientific authoring workflows re-execute thousands of lines of macro definitions, font metric lookups, and global paragraph optimizations on every keystroke. We introduce a deterministic fixed-point TeX virtual machine backed by copy-on-write equivalence-table page blocks and hash-verified early cutoff. When an author adjusts vertical spacing or edits prose on page $p$ of an $N$-page manuscript, compilation resumes in microseconds from checkpoint $C_{p-1}$, streams the updated page display list in single-digit milliseconds, and halts as soon as page-break state converges.
\end{abstract}

\vspace{2mm}
"#,
    );

    for sec in 1..=target_sections {
        if sec == appendix_sec {
            doc.push_str("\\newpage\n");
        }
        doc.push_str(&format!(
            "\\section{{Section {sec}: Convergence and Layout Stability Analysis}}\n"
        ));
        if sec == mid_sec {
            doc.push_str(&format!("% DYNAMIC_VSPACE_MARKER\n\\vspace{{{mid_vspace}}}\n"));
        }

        doc.push_str(&format!(
            "In section {sec}, we analyze how localized perturbations to vertical glue propagate across \
Knuth--Plass line-breaking graphs and page-builder queues \\cite{{knuth1984tex,plass1981optimal}}. \
Let $\\theta \\in \\R^{{d}}$ denote the parameter vector governing block heights and inter-line glue stretchability. \
Whenever total page stretch satisfies bounded badness under tolerance $\\tau = 200$, downstream checkpoints \
converge within at most one page boundary.\n\n"
        ));

        doc.push_str(&format!(
            "\\subsection{{ Variational Demerit Bounds ({sec}.1) }}\n"
        ));

        doc.push_str(
            "Consider a sequence of horizontal boxes separated by flexible glue specifications. \
The cumulative demerit objective balances cubic stretch ratios against adjacent fitness transitions:\n",
        );

        doc.push_str(&format!(
            "\\begin{{equation}}\n\\Loss_{{{sec}}}(\\theta) = \\sum_{{k=1}}^{{n}} \\frac{{\\alpha_k \\nabla f_k(\\theta)^2}}{{1 + \\beta_k \\sigma^2}} + \\lambda \\sqrt{{\\frac{{\\gamma + 1}}{{k + 1}}}} \\leq \\epsilon\n\\end{{equation}}\n\n"
        ));

        doc.push_str(
            "Empirical measurements across computer science, statistical physics, and optimization preprints \
confirm that over $94\\%$ of interactive edits---including figure spacing adjustments via \\texttt{\\textbackslash vspace}, \
caption refinements, and equation tweaks---leave downstream equivalence-table digests invariant after the edited page ships out.\n\n",
        );

        doc.push_str(&format!(
            "Furthermore, because control sequence bindings and dimension registers reside in 64-entry reference-counted \
copy-on-write slabs, capturing a full continuation snapshot at page boundary $p = {sec}$ copies only pointer metadata \
while sharing untouched macro definitions across the entire compilation session.\n\n"
        ));
    }

    doc.push_str(
        r#"\vspace{2mm}
\begin{thebibliography}{9}
\bibitem{knuth1984tex} Donald E. Knuth. \textit{The TeXbook}. Addison-Wesley, Reading, MA, 1984.
\bibitem{plass1981optimal} Michael F. Plass and Donald E. Knuth. Breaking paragraphs into lines. \textit{Software: Practice and Experience}, 11(11):1119--1184, 1981.
\end{thebibliography}

\end{document}
"#,
    );

    doc
}
