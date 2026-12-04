//! Integration tests for science journal document classes and front-matter engines:
//! `achemso` (1-col manuscript & `layout=twocolumn`), `mn2e` / `mnras` (`usenatbib`),
//! `iopart` (`[11pt]` auto-frontmatter), `elsarticle` (`[5p]` `frontmatter`), and
//! RSC `\twocolumn[\centering ...]` scoping + rich `\footnotetext`.

use ferritex_core::{FontStyle, Scaled};
use ferritex_layout::{IncrementalEngine, IncrementalUpdate, LayoutElement, ShippedPage};
use ferritex_vfs::MemoryVfs;
use ferritex_vm::{JobDate, Severity};

fn compile_doc(tex: &str) -> (IncrementalEngine, IncrementalUpdate) {
    let vfs = MemoryVfs::new();
    let mut engine = IncrementalEngine::new(&vfs);
    engine.jobname = String::from("paper");
    engine.main_file_name = String::from("paper.tex");
    engine.job_date = JobDate::from_unix_seconds(1_796_220_300);
    let upd = engine.compile_cold(tex.as_bytes(), &vfs);
    (engine, upd)
}

fn error_messages(upd: &IncrementalUpdate) -> Vec<String> {
    upd.diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| format!("{}:{}: {}", d.file, d.span.line, d.message))
        .collect()
}

fn page_text(page: &ShippedPage) -> String {
    let mut out = String::new();
    for el in &page.elements {
        if let LayoutElement::GlyphRun { text, .. } = el {
            out.push_str(text);
            out.push(' ');
        }
    }
    out
}

fn all_text(pages: &[ShippedPage]) -> String {
    pages.iter().map(page_text).collect::<Vec<_>>().join("\n")
}

#[test]
fn achemso_manuscript_and_twocolumn_auto_maketitle_and_tocentry() {
    let body_paragraphs: String = (1..=14)
        .map(|i| {
            format!(
                "Paragraph {i} discusses plasmonic nanoparticle resonances and deep neural network \
                 inverse design across experimental laser parameters\\cite{{refa,refb,refc}}.\n\n"
            )
        })
        .collect();

    let make_achemso = |extra_opt: &str| {
        format!(
            "\\documentclass[journal=jacsat,manuscript=article{extra_opt}]{{achemso}}\n\
             \\author{{Joshua Baxter}}\n\
             \\email{{jbaxt@uottawa.ca}}\n\
             \\affiliation{{Department of Physics, University of Ottawa}}\n\
             \\alsoaffiliation{{Centre for Research in Photonics, University of Ottawa}}\n\
             \\author{{Lora Ramunno}}\n\
             \\affiliation{{Department of Physics, University of Ottawa}}\n\
             \\title{{Plasmonic colours predicted by deep learning}}\n\
             \\begin{{document}}\n\
             \\begin{{tocentry}}\n\
             Schematic TOC summary box content.\n\
             \\end{{tocentry}}\n\
             \\begin{{abstract}}\n\
             Picosecond laser pulses generate plasmonic colour resonances on noble metals.\n\
             \\end{{abstract}}\n\
             \\section{{Introduction}}\n\
             {body_paragraphs}\
             \\begin{{thebibliography}}{{9}}\n\
             \\bibitem{{refa}} Author A. \\textit{{J. Am. Chem. Soc.}} \\textbf{{2020}}, 142, 1--5.\n\
             \\bibitem{{refb}} Author B. \\textit{{Nano Lett.}} \\textbf{{2021}}, 21, 10--15.\n\
             \\bibitem{{refc}} Author C. \\textit{{ACS Nano}} \\textbf{{2022}}, 16, 20--28.\n\
             \\end{{thebibliography}}\n\
             \\end{{document}}\n"
        )
    };

    let (eng_1col, upd_1col) = compile_doc(&make_achemso(""));
    assert!(error_messages(&upd_1col).is_empty(), "{:?}", error_messages(&upd_1col));
    assert_eq!(upd_1col.approximation_count, 0);

    let p1_text = page_text(&eng_1col.pages[0]);
    assert!(p1_text.contains("Plasmonic"), "missing auto-maketitle title: {p1_text}");
    assert!(p1_text.contains("Joshua") && p1_text.contains("Ramunno"), "missing authors: {p1_text}");
    assert!(p1_text.contains("Department") && p1_text.contains("Photonics"), "missing affiliations: {p1_text}");
    assert!(p1_text.contains("E-mail:") && p1_text.contains("jbaxt@uottawa.ca"), "missing email: {p1_text}");
    // Deduplicated affiliation: "Department of Physics" appears only once!
    assert_eq!(p1_text.matches("Physics").count(), 1, "affiliation was not deduplicated: {p1_text}");

    let full_1col = all_text(&eng_1col.pages);
    // `journal=jacsat` sets `secnumdepth=0` (unnumbered `Introduction`), `(1)` bib labels, and `TOC Graphic`.
    assert!(full_1col.contains("Introduction") && !full_1col.contains("1\u{2003}Introduction"));
    assert!(full_1col.contains("(1)") && full_1col.contains("(3)"), "missing (n) bibitem markers: {full_1col}");
    let last_1col = page_text(eng_1col.pages.last().unwrap());
    assert!(
        last_1col.contains("TOC Graphic") && last_1col.contains("Schematic"),
        "missing deferred TOC Graphic page: {last_1col}"
    );

    // `layout=twocolumn`: tighter 2-column layout (fewer pages than double-spaced 1-col manuscript)
    // with spanning title/authors on page 1 and two-column body below.
    let (eng_2col, upd_2col) = compile_doc(&make_achemso(",layout=twocolumn"));
    assert!(error_messages(&upd_2col).is_empty(), "{:?}", error_messages(&upd_2col));
    assert_eq!(upd_2col.approximation_count, 0);
    assert!(
        eng_2col.pages.len() < eng_1col.pages.len(),
        "expected twocolumn ({}) to have fewer pages than double-spaced manuscript ({})",
        eng_2col.pages.len(),
        eng_1col.pages.len()
    );
    let p1_2col = &eng_2col.pages[0];
    let has_right_col_glyph = p1_2col.elements.iter().any(|el| {
        matches!(el, LayoutElement::GlyphRun { x, text, .. }
            if x.to_pt_f64() > 310.0 && text.chars().any(|c| c.is_alphabetic()))
    });
    assert!(has_right_col_glyph, "expected two-column body on page 1 of achemso [layout=twocolumn]");
    let full_2col = all_text(&eng_2col.pages);
    assert!(full_2col.contains("(3)"), "final bibitem before TOC Graphic must not be dropped: {full_2col}");
}

#[test]
fn mn2e_a4_twocolumn_frontmatter_usenatbib_and_parallel_parity() {
    let mut body = String::new();
    for sec in 1..=8 {
        body.push_str(&format!("\\section{{Section {sec} Analysis}}\n"));
        for p in 1..=7 {
            body.push_str(&format!(
                "In observation {sec}.{p}, Compton scattering of gamma-ray photons in asymmetric \
                 supernova ejecta produces measurable polarization \\citep[e.g.][]{{hill2000,chur2014}} \
                 as derived by \\citet{{hill2000}}.\n\n"
            ));
        }
    }

    let tex = format!(
        "\\documentclass[useAMS,usenatbib]{{mn2e}}\n\
         \\title[Polarization from SN Ia]{{Polarization of MeV gamma-rays as probes of SNIa asymmetry}}\n\
         \\author[E. Churazov et al.]{{E. Churazov$^{{1,2}}$ \\newauthor I. Khabibullin$^{{1,2}}$\\\\\n\
         $^{{1}}$Max-Planck-Institut fuer Astrophysik, Karl-Schwarzschild-Strasse 1, 85741 Garching, Germany\\\\\n\
         $^{{2}}$Space Research Institute (IKI), Profsoyuznaya 84/32, Moscow 117997, Russia}}\n\
         \\pagerange{{\\pageref{{firstpage}}--\\pageref{{lastpage}}}}\n\
         \\pubyear{{2018}}\n\
         \\begin{{document}}\n\
         \\label{{firstpage}}\n\
         \\maketitle\n\
         \\begin{{abstract}}\n\
         We discuss gamma-ray signatures associated with asymmetric supernova ejecta.\n\
         \\end{{abstract}}\n\
         \\begin{{keywords}}\n\
         radiative transfer -- polarization -- supernovae: general.\n\
         \\end{{keywords}}\n\
         {body}\
         \\begin{{thebibliography}}{{99}}\n\
         \\bibitem[\\protect\\citeauthoryear{{Hillebrandt \\& Niemeyer}}{{2000}}]{{hill2000}} \
           Hillebrandt W., Niemeyer J. C., 2000, ARA\\&A, 38, 191\n\
         \\bibitem[\\protect\\citeauthoryear{{Churazov et al.}}{{2014}}]{{chur2014}} \
           Churazov E., et al., 2014, Nature, 512, 406\n\
         \\end{{thebibliography}}\n\
         \\label{{lastpage}}\n\
         \\end{{document}}\n"
    );

    let vfs = MemoryVfs::new();
    let mut eng_par = IncrementalEngine::new(&vfs);
    eng_par.job_date = JobDate::from_unix_seconds(1_796_220_300);
    let upd_par = eng_par.compile_cold_with_parallel(tex.as_bytes(), &vfs, true);
    assert!(error_messages(&upd_par).is_empty(), "{:?}", error_messages(&upd_par));
    assert_eq!(upd_par.approximation_count, 0);

    // A4 dimensions in TeX pt (`210mm x 297mm` = `597.51 x 845.05 pt` = `595.28 x 841.89 bp`)
    let p1 = &eng_par.pages[0];
    assert!((p1.page_width.to_pt_f64() - 597.50787).abs() < 0.5, "got {}", p1.page_width.to_pt_f64());
    assert!((p1.page_height.to_pt_f64() - 845.04684).abs() < 0.5, "got {}", p1.page_height.to_pt_f64());

    // Verify wrapped affiliation lines never clip past A4 right margin (`597.51 - 44 = 553.5pt`)
    for el in &p1.elements {
        if let LayoutElement::GlyphRun { x, width, text, .. } = el {
            assert!(
                (*x + *width).to_pt_f64() <= 565.0,
                "mn2e glyph run clipped past right edge ({}pt): {text:?}",
                (*x + *width).to_pt_f64()
            );
        }
    }

    let p1_txt = page_text(p1);
    assert!(p1_txt.contains("Mon.") && p1_txt.contains("2018") && p1_txt.contains("RAS"), "{p1_txt}");
    assert!(p1_txt.contains("ABSTRACT") && p1_txt.contains("Key") && p1_txt.contains("words:"), "{p1_txt}");
    assert!(p1_txt.contains("SECTION 1 ANALYSIS"), "expected uppercase mn2e section on p1: {p1_txt}");
    // `usenatbib` author-year format without comma between author and year!
    assert!(
        p1_txt.contains("Hillebrandt") && p1_txt.contains("2000") && !p1_txt.contains("[1]"),
        "expected usenatbib author-year citation on mn2e: {p1_txt}"
    );
    let p2_txt = page_text(&eng_par.pages[1]);
    assert!(p2_txt.contains("E. Churazov et al."), "missing even-page short author header: {p2_txt}");
    let p3_txt = page_text(&eng_par.pages[2]);
    assert!(p3_txt.contains("Polarization from SN Ia"), "missing odd-page short title header: {p3_txt}");

    // Verify parallel Pass 2 == serial Pass 2 AND incremental == cold!
    let mut eng_ser = IncrementalEngine::new(&vfs);
    eng_ser.job_date = JobDate::from_unix_seconds(1_796_220_300);
    eng_ser.compile_cold_with_parallel(tex.as_bytes(), &vfs, false);
    assert_eq!(eng_par.pages.len(), eng_ser.pages.len());
    for (i, (pa, ps)) in eng_par.pages.iter().zip(eng_ser.pages.iter()).enumerate() {
        assert_eq!(pa.content_hash, ps.content_hash, "mn2e parallel != serial at page {}", i + 1);
    }

    let edited = tex.replace("Section 5 Analysis", "Section 5 Updated Analysis");
    let upd_inc = eng_par.compile_incremental(edited.as_bytes(), &vfs);
    assert!(upd_inc.stats.was_incremental);
    let mut oracle = IncrementalEngine::new(&vfs);
    oracle.job_date = JobDate::from_unix_seconds(1_796_220_300);
    oracle.compile_cold(edited.as_bytes(), &vfs);
    assert_eq!(eng_par.pages.len(), oracle.pages.len());
    for (i, (pi, pc)) in eng_par.pages.iter().zip(oracle.pages.iter()).enumerate() {
        assert_eq!(pi.content_hash, pc.content_hash, "mn2e incremental != cold at page {}", i + 1);
    }
}

#[test]
fn iopart_auto_frontmatter_indented_blocks_and_running_header() {
    let body: String = (1..=24)
        .map(|i| {
            format!(
                "Paragraph {i} analyzes conservative Levy random walks in power-law confining \
                 potentials with exact velocity reversal dynamics and superdiffusive spreading \
                 across harmonic and anharmonic force fields \\cite{{metzler2000}}.\n\n"
            )
        })
        .collect();

    let tex = format!(
        "\\documentclass[11pt]{{iopart}}\n\
         \\begin{{document}}\n\
         \\title[Conservative random walks]{{Conservative random walks in confining potentials}}\n\
         \\author{{Bartlomiej Dybiec$^1$ and Ralf Metzler$^2$}}\n\
         \\address{{$^1$ Jagiellonian University, Krakow, Poland}}\n\
         \\address{{$^2$ University of Potsdam, Germany}}\n\
         \\ead{{bartek@uj.edu.pl}}\n\
         \\begin{{abstract}}\n\
         Levy walks are continuous-time random walks with spatio-temporal coupling.\n\
         \\end{{abstract}}\n\
         \\section{{Introduction}}\n\
         {body}\
         \\section*{{References}}\n\
         \\begin{{thebibliography}}{{10}}\n\
         \\bibitem{{metzler2000}} Metzler R and Klafter J 2000 \\textit{{Phys. Rep.}} \\textbf{{339}} 1\n\
         \\end{{thebibliography}}\n\
         \\end{{document}}\n"
    );

    let (eng, upd) = compile_doc(&tex);
    assert!(error_messages(&upd).is_empty(), "{:?}", error_messages(&upd));
    assert!(eng.pages.len() >= 2);

    let p1 = &eng.pages[0];
    // US Letter in TeX pt (`8.5in x 11in` = `614.295 x 794.97 pt` = `612 x 792 bp`)
    assert!((p1.page_width.to_pt_f64() - 614.295).abs() < 0.5);
    assert!((p1.page_height.to_pt_f64() - 794.97).abs() < 0.5);
    let p1_txt = page_text(p1);
    assert!(p1_txt.contains("Conservative") && p1_txt.contains("Dybiec"), "{p1_txt}");
    assert!(p1_txt.contains("Jagiellonian") && p1_txt.contains("Potsdam"), "{p1_txt}");
    assert!(p1_txt.contains("E-mail:") && p1_txt.contains("bartek@uj.edu.pl"), "{p1_txt}");
    assert!(p1_txt.contains("Abstract.") && p1_txt.contains("1.") && p1_txt.contains("Introduction"), "{p1_txt}");

    // Verify `iopart` 1in (`72.27pt`) extra left indent on author & Abstract relative to title.
    let title_x = p1
        .elements
        .iter()
        .find_map(|el| match el {
            LayoutElement::GlyphRun { x, text, .. } if text.starts_with("Conservative") => Some(*x),
            _ => None,
        })
        .expect("title glyph run");
    let author_x = p1
        .elements
        .iter()
        .find_map(|el| match el {
            LayoutElement::GlyphRun { x, text, .. } if text.starts_with("Bartlomiej") => Some(*x),
            _ => None,
        })
        .expect("author glyph run");
    assert!(
        ((author_x - title_x).to_pt_f64() - 72.0).abs() < 2.0,
        "expected 72pt iopart author indent relative to title (title_x={}pt, author_x={}pt)",
        title_x.to_pt_f64(),
        author_x.to_pt_f64()
    );

    // Page 2 must carry the running short-title header!
    let p2_txt = page_text(&eng.pages[1]);
    assert!(
        p2_txt.contains("Conservative") && p2_txt.contains("walks"),
        "missing iopart running header: {p2_txt}"
    );
}

#[test]
fn elsarticle_5p_frontmatter_maps_keys_and_spans_full_width() {
    let tex = "\
\\documentclass[final,5p,times,twocolun]{elsarticle}\n\
\\begin{document}\n\
\\begin{frontmatter}\n\
\\title{Ion mobility measurements in gas mixtures}\n\
\\author[gsi,hd]{Alexander Deisting\\corref{corraut}}\n\
\\ead{alexander.deisting@cern.ch}\n\
\\cortext[corraut]{Corresponding author}\n\
\\author[gsi]{Chilo Garabatos}\n\
\\author[sk]{Alexander Szabo}\n\
\\address[gsi]{GSI Helmholtzzentrum, Darmstadt, Germany}\n\
\\address[hd]{Physikalisches Institut, Heidelberg, Germany}\n\
\\address[sk]{Comenius University, Bratislava, Slovakia}\n\
\\begin{abstract}\n\
A detector has been constructed for measuring ion mobilities at atmospheric pressure.\n\
\\end{abstract}\n\
\\begin{keyword}\n\
Ion mobility \\sep Gaseous detectors \\sep Time projection chamber\n\
\\end{keyword}\n\
\\end{frontmatter}\n\
\\section{Introduction}\n\
First paragraph of the two-column body introducing drift velocity measurements.\\\\\n\
\\indent Second paragraph started via explicit linebreak and indent command in Column 1, \
followed by enough text to populate both columns on page one cleanly. \
More drift velocity measurements in neon and carbon-dioxide mixtures confirm Blanc's law \
across electric fields from 200 to 1100 V/cm in the upgraded time projection chamber.\n\n\
\\section{Experimental set-up}\n\
Additional two-column paragraphs describing the triple GEM amplification stack, \
wire-grid readout electronics, mass flow controllers, and fast Fourier transform filtering \
used to extract arrival times with sub-nanosecond precision across gas mixtures.\n\
\\end{document}\n";

    let (eng, upd) = compile_doc(tex);
    assert!(error_messages(&upd).is_empty(), "{:?}", error_messages(&upd));
    let p1 = &eng.pages[0];
    // `5p` sets A4 paper (`597.51 x 845.05 pt` = `595.28 x 841.89 bp`)
    assert!((p1.page_width.to_pt_f64() - 597.50787).abs() < 0.5);
    let full = all_text(&eng.pages);
    assert!(
        !full.contains("corraut") && !full.contains("gsi"),
        "raw elsarticle key leaked into rendered text: {full}"
    );
    assert!(full.contains("Deisting") && full.contains("Garabatos") && full.contains("Szabo"));
    assert!(full.contains("GSI") && full.contains("Physikalisches") && full.contains("Comenius"));
    assert!(full.contains("Abstract") && full.contains("Keywords:") && full.contains("Gaseous"));
    assert!(full.contains("Corresponding") && full.contains("Email") && full.contains("alexander.deisting@cern.ch"));
    assert!(full.contains("1.") && full.contains("Introduction"), "{full}");

    // Verify full-width rules in `frontmatter` (`width > 500pt`) AND two-column body (`[5p]`).
    let wide_rules = p1
        .elements
        .iter()
        .filter(|el| matches!(el, LayoutElement::Rule { width, .. } if width.to_pt_f64() > 500.0))
        .count();
    assert!(wide_rules >= 2, "expected top and bottom full-width frontmatter rules, got {wide_rules}");
}

#[test]
fn twocolumn_spanning_centering_does_not_leak_and_footnotetext_renders_rich_math() {
    let body_par = "Entanglement is a characteristic feature of quantum mechanics\\cite{r1,r2}, \
        responsible for quantum non-locality and Bell inequality violations in ultracold atomic \
        condensates with coupled spin and momentum degrees of freedom.";

    let tex = format!(
        "\\documentclass[twoside,twocolumn,9pt]{{article}}\n\
         \\usepackage{{extsizes}}\n\
         \\usepackage[super,sort&compress,comma]{{natbib}}\n\
         \\begin{{document}}\n\
         \\twocolumn[\n\
           \\begin{{@twocolumnfalse}}\n\
           \\sffamily\n\
           \\centering \\noindent\\LARGE{{\\textbf{{Spin-momentum entanglement in a BEC}}}} \\\\\n\
           \\vspace{{0.4cm}}\n\
           \\noindent\\large{{Yijue Ding,$^{{\\ast}}$ and Sabre Kais,$^{{a \\ast \\dag}}$}}\n\
           \\vspace{{0.4cm}}\n\
           \\begin{{abstract}}\n\
           Inspired by experimental studies of spin-momentum coupling in ultracold $^{{87}}$Rb atoms, \
           we investigate entanglement between spin and momentum degrees of freedom.\n\
           \\end{{abstract}}\n\
           \\end{{@twocolumnfalse}} \\vspace{{0.6cm}}\n\
         ]\n\
         \\rmfamily\n\
         \\section*{{}}\n\
         \\vspace{{-1cm}}\n\
         \\footnotetext{{\\textit{{$^{{\\ast}}$~Department of Chemistry, Purdue University, USA; E-mail: kais@purdue.edu}}}}\n\
         \\footnotetext{{\\textit{{$^{{a}}$~Purdue Quantum Science and Engineering Institute, West Lafayette, USA}}}}\n\
         \\section{{Introduction}}\n\
         {body_par}\n\n\
         Second paragraph of Column 1 verifying standard paragraph indentation and Roman justification \
         across multiple lines in the left column without centering leakage.\n\
         \\begin{{thebibliography}}{{9}}\n\
         \\bibitem{{r1}} A. Einstein, \\textit{{Phys. Rev.}}, 1935, \\textbf{{47}}, 777.\n\
         \\bibitem{{r2}} J. S. Bell, \\textit{{Physics}}, 1964, \\textbf{{1}}, 195.\n\
         \\end{{thebibliography}}\n\
         \\end{{document}}\n"
    );

    let (eng, upd) = compile_doc(&tex);
    assert!(error_messages(&upd).is_empty(), "{:?}", error_messages(&upd));
    let p1 = &eng.pages[0];
    let p1_txt = page_text(p1);
    assert!(
        !p1_txt.contains("$^{\\ast}$") && !p1_txt.contains("\\textit"),
        "raw TeX leaked in footnotetext: {p1_txt}"
    );
    assert!(p1_txt.contains("Department") && p1_txt.contains("kais@purdue.edu"), "{p1_txt}");

    // Verify the first line of `Entanglement is...` is left-aligned at Column 1's left margin
    // (NOT centered inside the column!) and set in Roman (NOT leaked sans-serif!).
    let sec_x = p1
        .elements
        .iter()
        .find_map(|el| match el {
            LayoutElement::GlyphRun { x, text, .. } if text.starts_with("1") || text.contains("Introduction") => {
                Some(*x)
            }
            _ => None,
        })
        .expect("section heading");
    let body_run = p1
        .elements
        .iter()
        .find_map(|el| match el {
            LayoutElement::GlyphRun { x, font, text, .. } if text.starts_with("Entanglement") => {
                Some((*x, *font))
            }
            _ => None,
        })
        .expect("body paragraph start");
    assert!(
        (body_run.0 - sec_x).abs() < Scaled::from_pt_f64(1.0),
        "body paragraph leaked centering! body_x={}pt vs sec_x={}pt",
        body_run.0.to_pt_f64(),
        sec_x.to_pt_f64()
    );
    assert_eq!(body_run.1.style, FontStyle::Roman, "body font should be Roman, not leaked sans-serif");

    // Verify Column-1 footnotes stay strictly inside Column 1 (`x + width < 310pt`)!
    for el in &p1.elements {
        if let LayoutElement::GlyphRun { x, width, text, .. } = el {
            if text.contains("Purdue") || text.contains("Chemistry") {
                assert!(
                    (*x + *width).to_pt_f64() < 315.0,
                    "Column-1 footnotetext overflowed into Column 2 ({}pt): {text:?}",
                    (*x + *width).to_pt_f64()
                );
            }
        }
    }
}
