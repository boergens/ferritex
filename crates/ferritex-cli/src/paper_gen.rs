//! Synthetic benchmark paper for `ferritex bench` (and the `serve` demo document).
//!
//! The paper is generated text in the style of a CS paper. It is not taken from arXiv. It only
//! uses `article` and `amsmath`, so `pdflatex` compiles it too, which lets `bench` time and compare
//! both engines on the same input.

/// The three `\vspace` sites and the other knobs the edit scenarios of `ferritex bench` turn.
///
/// Every field is spelled out so that an edit scenario is "this field changed", and a reader of
/// the benchmark output can see exactly which source bytes differ between two states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BenchPaper {
    pub sections: usize,
    /// Put a `\newpage` before section `appendix_section()`. A forced page break makes the page
    /// boundaries after it identical whatever happens before it, which is what lets the
    /// incremental engine's early cutoff fire after a mid-paper edit. Real papers rarely have
    /// one, so `bench` runs its edit scenarios with and without it.
    pub plant_newpage: bool,
    /// `\vspace` right after the abstract (on page 1).
    pub top_vspace: String,
    /// `\vspace` after the heading of section `mid_section()`.
    pub mid_vspace: String,
    /// `\vspace` before the bibliography (on the last page).
    pub tail_vspace: String,
    /// Insert the word "carefully" into the first paragraph of section `mid_section()`.
    pub mid_extra_word: bool,
}

impl BenchPaper {
    pub fn new(sections: usize) -> Self {
        Self {
            sections,
            plant_newpage: false,
            top_vspace: "2mm".into(),
            mid_vspace: "2.0mm".into(),
            tail_vspace: "2mm".into(),
            mid_extra_word: false,
        }
    }

    pub fn mid_section(&self) -> usize {
        (self.sections / 2).max(2)
    }

    /// The section that the planted `\newpage` (if any) precedes.
    pub fn appendix_section(&self) -> usize {
        ((self.sections * 2) / 3).max(self.mid_section() + 2)
    }

    pub fn render(&self) -> String {
        let mid_sec = self.mid_section();
        let appendix_sec = self.appendix_section();
        let mut doc = String::with_capacity(self.sections * 2600 + 2048);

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

"#,
        );
        doc.push_str(&format!("\\vspace{{{}}}\n", self.top_vspace));

        for sec in 1..=self.sections {
            if self.plant_newpage && sec == appendix_sec {
                doc.push_str("\\newpage\n");
            }
            doc.push_str(&format!(
                "\\section{{Section {sec}: Convergence and Layout Stability Analysis}}\n"
            ));
            if sec == mid_sec {
                doc.push_str(&format!(
                    "% DYNAMIC_VSPACE_MARKER\n\\vspace{{{}}}\n",
                    self.mid_vspace
                ));
            }
            let adverb = if sec == mid_sec && self.mid_extra_word {
                "carefully "
            } else {
                ""
            };

            doc.push_str(&format!(
                "In section {sec}, we {adverb}analyze how localized perturbations to vertical glue propagate across \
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

        doc.push_str(&format!("\\vspace{{{}}}\n", self.tail_vspace));
        doc.push_str(
            r#"\begin{thebibliography}{9}
\bibitem{knuth1984tex} Donald E. Knuth. \textit{The TeXbook}. Addison-Wesley, Reading, MA, 1984.
\bibitem{plass1981optimal} Michael F. Plass and Donald E. Knuth. Breaking paragraphs into lines. \textit{Software: Practice and Experience}, 11(11):1119--1184, 1981.
\end{thebibliography}

\end{document}
"#,
        );

        doc
    }
}

/// The document `ferritex serve` shows when started without a file. Kept with its original
/// signature for `serve`; note that it plants the `\newpage` (see `BenchPaper::plant_newpage`).
pub fn generate_arxiv_benchmark_paper(target_sections: usize, mid_vspace: &str) -> String {
    let mut paper = BenchPaper::new(target_sections);
    paper.plant_newpage = true;
    paper.mid_vspace = mid_vspace.to_string();
    paper.render()
}

/// Generates a large (~280-page for `sections = 400`) multi-section cross-referenced manuscript
/// with `\label`, forward & backward `\ref`, `\eqref`, `\pageref`, `\cite`, equations, and
/// footnotes so `ferritex bench` measures full two-pass (`Pass 1 + sharded Pass 2`) cold
/// compilation, multi-core PDF generation, multi-core SVG rendering, and SyncTeX output.
pub fn generate_large_xref_benchmark_paper(sections: usize) -> String {
    let sections = sections.max(2);
    let mut doc = String::with_capacity(sections * 2700 + 2048);
    doc.push_str(
        r#"\documentclass[10pt]{article}
\usepackage{amsmath}
\newcommand{\R}{\mathbf{R}}
\newcommand{\Loss}{\mathcal{L}}

\title{Multi-Core Typesetting and Parallel PDF Generation for Book-Scale Scientific Manuscripts}
\author{Evelyn Vance \quad Marcus Chen \quad Priya Subramanian \\ Systems \& Programming Languages Group}
\date{December 2026}

\begin{document}
\maketitle

\begin{abstract}
Book-length technical monographs, theses, and comprehensive survey papers routinely span hundreds of pages with dense forward and backward cross-references (\ref{sec:s200}, page~\pageref{sec:s350}) and bibliography citations \cite{knuth1984tex,plass1981optimal}. We evaluate end-to-end multi-core compilation across checkpoint-sharded Pass-2 typesetting, fused parallel PDF stream generation, and concurrent SVG/SyncTeX serialization.
\end{abstract}

"#,
    );

    for sec in 1..=sections {
        let fwd = ((sec * 13 + 47) % sections) + 1;
        let bwd = if sec > 5 { sec - 5 } else { sections };
        doc.push_str(&format!(
            "\\section{{Section {sec}: Sharded Continuation and Layout Convergence}}\\label{{sec:s{sec}}}\n"
        ));
        doc.push_str(&format!(
            "In Section~{sec} (compare Section~\\ref{{sec:s{fwd}}} on page~\\pageref{{sec:s{fwd}}} and \
Section~\\ref{{sec:s{bwd}}} on page~\\pageref{{sec:s{bwd}}}), we analyze how localized perturbations \
to vertical glue propagate across Knuth--Plass line-breaking graphs and page-builder queues \
\\cite{{knuth1984tex,plass1981optimal}}. Let $\\theta \\in \\R^{{d}}$ denote the parameter vector \
governing block heights and inter-line glue stretchability.\n\n"
        ));
        doc.push_str(&format!(
            "\\subsection{{Variational Demerit Bounds ({sec}.1)}}\n"
        ));
        doc.push_str(&format!(
            "Consider a sequence of horizontal boxes separated by flexible glue specifications \
coupled to equation~\\eqref{{eq:e{fwd}}}. The cumulative demerit objective balances cubic stretch \
ratios against adjacent fitness transitions:\n"
        ));
        doc.push_str(&format!(
            "\\begin{{equation}}\\label{{eq:e{sec}}}\n\
\\Loss_{{{sec}}}(\\theta) = \\sum_{{k=1}}^{{n}} \\frac{{\\alpha_k \\nabla f_k(\\theta)^2}}{{1 + \\beta_k \\sigma^2}} + \\lambda \\sqrt{{\\frac{{\\gamma + 1}}{{k + 1}}}} \\leq \\epsilon\n\
\\end{{equation}}\n\n"
        ));
        doc.push_str(
            "Empirical measurements across computer science, statistical physics, and optimization preprints \
confirm that over $94\\%$ of interactive edits---including figure spacing adjustments via \\texttt{\\textbackslash vspace}, \
caption refinements, and equation tweaks---leave downstream equivalence-table digests invariant after the edited page ships out",
        );
        if sec % 10 == 0 {
            doc.push_str(&format!(
                "\\footnote{{Cross-check at Section~{sec} against equation~\\eqref{{eq:e{bwd}}}.}}"
            ));
        }
        doc.push_str(".\n\n");
        doc.push_str(&format!(
            "Furthermore, because control sequence bindings and dimension registers reside in 64-entry reference-counted \
copy-on-write slabs, capturing a full continuation snapshot at page boundary $p = {sec}$ copies only pointer metadata \
while sharing untouched macro definitions across worker threads.\n\n"
        ));
    }

    doc.push_str(
        r#"\begin{thebibliography}{9}
\bibitem{knuth1984tex} Donald E. Knuth. \textit{The TeXbook}. Addison-Wesley, Reading, MA, 1984.
\bibitem{plass1981optimal} Michael F. Plass and Donald E. Knuth. Breaking paragraphs into lines. \textit{Software: Practice and Experience}, 11(11):1119--1184, 1981.
\end{thebibliography}

\end{document}
"#,
    );
    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_generator_is_unchanged_apart_from_the_new_knobs() {
        // `serve` depends on this exact document: \newpage planted, 2mm top/tail \vspace.
        let doc = generate_arxiv_benchmark_paper(16, "2.0mm");
        assert_eq!(doc.matches("\\newpage").count(), 1);
        assert!(doc.contains("\\end{abstract}\n\n\\vspace{2mm}\n\\section{Section 1:"));
        assert!(doc.contains("% DYNAMIC_VSPACE_MARKER\n\\vspace{2.0mm}\n"));
        assert!(doc.contains("\\vspace{2mm}\n\\begin{thebibliography}"));
    }

    #[test]
    fn default_bench_paper_has_no_planted_newpage() {
        let paper = BenchPaper::new(40);
        let doc = paper.render();
        assert!(!doc.contains("\\newpage"));
        let mut planted = paper.clone();
        planted.plant_newpage = true;
        let planted_doc = planted.render();
        assert_eq!(planted_doc.matches("\\newpage").count(), 1);
        assert!(planted_doc.contains(&format!(
            "\\newpage\n\\section{{Section {}:",
            paper.appendix_section()
        )));
    }

    #[test]
    fn each_knob_changes_exactly_its_own_site() {
        let base = BenchPaper::new(12);
        let base_doc = base.render();
        let mut word = base.clone();
        word.mid_extra_word = true;
        let word_doc = word.render();
        assert_eq!(word_doc.len(), base_doc.len() + "carefully ".len());
        assert_eq!(word_doc.matches("carefully").count(), 1);

        let mut mid = base.clone();
        mid.mid_vspace = "-4.0mm".into();
        let mid_doc = mid.render();
        assert_eq!(mid_doc.replace("\\vspace{-4.0mm}", "\\vspace{2.0mm}"), base_doc);
    }
}
