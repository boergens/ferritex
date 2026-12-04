//! Names of the native LaTeX layer: LaTeX lengths, counters and commands, and the package list.

use crate::vm::*;
use ferritex_core::eqtb::BoxReg;

impl<'a> TexVm<'a> {
    pub fn register_latex_layer(&mut self) {
        {
            // LaTeX high-level authoring & structural builtins (active when not dumping pure `plain.tex`)
            let values = &prim_values()[CORE_PRIMS.len()..];
            for (&(name, _), &value) in LATEX_PRIMS.iter().zip(values) {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::Primitive(value), true);
            }

            let latex_dimens = [
                ("textwidth", DimenReg::FULL_TEXTWIDTH),
                ("linewidth", DimenReg::LATEX_LINEWIDTH),
                ("columnwidth", DimenReg::COLUMNWIDTH),
                ("columnsep", DimenReg::COLUMN_SEP),
                ("columnseprule", DimenReg::COLUMN_SEP_RULE),
                ("textheight", DimenReg::VSIZE),
                ("paperwidth", DimenReg::PDF_PAGE_WIDTH),
                ("paperheight", DimenReg::PDF_PAGE_HEIGHT),
                ("oddsidemargin", DimenReg::LATEX_ODDSIDEMARGIN),
                ("evensidemargin", DimenReg::LATEX_EVENSIDEMARGIN),
                ("topmargin", DimenReg::LATEX_TOPMARGIN),
                ("headheight", DimenReg::LATEX_HEADHEIGHT),
                ("headsep", DimenReg::LATEX_HEADSEP),
                ("footskip", DimenReg::LATEX_FOOTSKIP),
                ("tabcolsep", DimenReg::LATEX_TABCOLSEP),
                ("arraycolsep", DimenReg::LATEX_ARRAYCOLSEP),
                ("fboxsep", DimenReg::LATEX_FBOXSEP),
                ("fboxrule", DimenReg::LATEX_FBOXRULE),
                ("doublerulesep", DimenReg::LATEX_DOUBLERULESEP),
                ("extrarowheight", DimenReg::LATEX_EXTRAROWHEIGHT),
                ("marginparwidth", DimenReg::LATEX_MARGINPARWIDTH),
                ("marginparsep", DimenReg::LATEX_MARGINPARSEP),
                ("marginparpush", DimenReg::LATEX_MARGINPARPUSH),
                ("unitlength", DimenReg::LATEX_UNITLENGTH),
                ("labelwidth", DimenReg::LATEX_LABELWIDTH),
                ("labelsep", DimenReg::LATEX_LABELSEP),
                ("leftmargin", DimenReg::LATEX_LEFTMARGIN),
                ("leftmargini", DimenReg::LATEX_LEFTMARGINI),
                ("leftmarginii", DimenReg::LATEX_LEFTMARGINII),
                ("leftmarginiii", DimenReg::LATEX_LEFTMARGINIII),
                ("leftmarginiv", DimenReg::LATEX_LEFTMARGINIV),
                ("leftmarginv", DimenReg::LATEX_LEFTMARGINV),
                ("leftmarginvi", DimenReg::LATEX_LEFTMARGINVI),
                ("rightmargin", DimenReg::LATEX_RIGHTMARGIN),
                ("listparindent", DimenReg::LATEX_LISTPARINDENT),
                ("itemindent", DimenReg::LATEX_ITEMINDENT),
                ("footnotesep", DimenReg::LATEX_FOOTNOTESEP),
                ("heavyrulewidth", DimenReg::LATEX_HEAVYRULEWIDTH),
                ("lightrulewidth", DimenReg::LATEX_LIGHTRULEWIDTH),
                ("cmidrulewidth", DimenReg::LATEX_CMIDRULEWIDTH),
                ("aboverulesep", DimenReg::LATEX_ABOVERULESEP),
                ("belowrulesep", DimenReg::LATEX_BELOWRULESEP),
                ("abovetopsep", DimenReg::LATEX_ABOVETOPSEP),
                ("belowbottomsep", DimenReg::LATEX_BELOWBOTTOMSEP),
                ("defaultaddspace", DimenReg::LATEX_DEFAULTADDSPACE),
                ("cmidrulesep", DimenReg::LATEX_CMIDRULESEP),
                ("cmidrulekern", DimenReg::LATEX_CMIDRULEKERN),
                ("LTcapwidth", DimenReg::LATEX_LTCAPWIDTH),
                ("ULdepth", DimenReg::LATEX_ULDEPTH),
                ("ALG@thistlm", DimenReg::LATEX_ALG_THISTLM),
                ("xymatrixcolsep", DimenReg::LATEX_XYMATRIXCOLSEP),
                ("xymatrixrowsep", DimenReg::LATEX_XYMATRIXROWSEP),
                ("bibindent", DimenReg::LATEX_BIBINDENT),
            ];
            for (name, reg) in latex_dimens {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::DimenDef(reg as u16), true);
            }
            if self.eqtb.dimen(DimenReg::COLUMNWIDTH).sp() == 0 {
                self.eqtb
                    .set_dimen(DimenReg::COLUMNWIDTH, self.eqtb.dimen(DimenReg::HSIZE), true);
            }

            let latex_skips = [
                ("floatsep", SkipReg::LATEX_FLOATSEP),
                ("textfloatsep", SkipReg::LATEX_TEXTFLOATSEP),
                ("intextsep", SkipReg::LATEX_INTEXTSEP),
                ("dblfloatsep", SkipReg::LATEX_DBLFLOATSEP),
                ("dbltextfloatsep", SkipReg::LATEX_DBLTEXTFLOATSEP),
                ("abovecaptionskip", SkipReg::LATEX_ABOVECAPTIONSKIP),
                ("belowcaptionskip", SkipReg::LATEX_BELOWCAPTIONSKIP),
                ("itemsep", SkipReg::LATEX_ITEMSEP),
                ("topsep", SkipReg::LATEX_TOPSEP),
                ("partopsep", SkipReg::LATEX_PARTOPSEP),
                ("parsep", SkipReg::LATEX_PARSEP),
                ("bibsep", SkipReg::LATEX_BIBSEP),
                ("bibhang", SkipReg::LATEX_BIBHANG),
                ("algorithmicindent", SkipReg::LATEX_ALGORITHMICINDENT),
                ("headwidth", SkipReg::LATEX_HEADWIDTH),
            ];
            for (name, reg) in latex_skips {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::SkipDef(reg as u16), true);
            }
            let urlmuskip_id = self.interner.intern("Urlmuskip");
            self.eqtb.set_cs(
                urlmuskip_id,
                CsBinding::MuskipDef(MuskipReg::LATEX_URLMUSKIP as u16),
                true,
            );

            // Standard engine/class/conference conditionals (`ifpdf.sty`, `IEEEtran.cls`, `cvpr.sty`, `acl.sty`)
            for true_if in [
                "ifpdf",
                "ifCLASSINFOpdf",
                "ifcvprfinal",
                "ificcvfinal",
                "ifaclfinal",
                "ifwacvfinal",
                "ifoptionfinal",
            ] {
                let id = self.interner.intern(true_if);
                self.eqtb
                    .set_cs(id, CsBinding::Primitive(PrimId::IfTrue as u16), true);
            }
            for false_if in [
                "ifxetex",
                "ifluatex",
                "ifvtex",
                "ifCLASSOPTIONcompsoc",
                "ifCLASSOPTIONcaptionsoff",
                "ifCLASSOPTIONpeerreview",
                "ifCLASSOPTIONconference",
                "if@twocolumn",
            ] {
                let id = self.interner.intern(false_if);
                self.eqtb
                    .set_cs(id, CsBinding::Primitive(PrimId::IfFalse as u16), true);
            }

            for (cname, creg) in [
                ("interdisplaylinepenalty", CountReg::LATEX_INTERDISPLAYLINE_PENALTY),
                ("secnumdepth", CountReg::LATEX_SECNUMDEPTH),
                ("tocdepth", CountReg::LATEX_TOCDEPTH),
                ("c@secnumdepth", CountReg::LATEX_SECNUMDEPTH),
                ("c@tocdepth", CountReg::LATEX_TOCDEPTH),
                ("bottomnumber", CountReg::LATEX_BOTTOMNUMBER),
                ("topnumber", CountReg::LATEX_TOPNUMBER),
                ("totalnumber", CountReg::LATEX_TOTALNUMBER),
                ("dbltopnumber", CountReg::LATEX_DBLTOPNUMBER),
                ("c@bottomnumber", CountReg::LATEX_BOTTOMNUMBER),
                ("c@topnumber", CountReg::LATEX_TOPNUMBER),
                ("c@totalnumber", CountReg::LATEX_TOTALNUMBER),
                ("c@dbltopnumber", CountReg::LATEX_DBLTOPNUMBER),
                ("c@page", CountReg::PAGE_NO),
                ("c@section", CountReg::SECTION_NO),
                ("c@subsection", CountReg::SUBSECTION_NO),
                ("c@subsubsection", CountReg::SUBSUBSECTION_NO),
                ("c@paragraph", CountReg::PARAGRAPH_NO),
                ("c@subparagraph", CountReg::SUBPARAGRAPH_NO),
                ("c@part", CountReg::PART_NO),
                ("c@chapter", CountReg::CHAPTER_NO),
                ("c@equation", CountReg::EQUATION_NO),
                ("c@figure", CountReg::FIGURE_NO),
                ("c@table", CountReg::TABLE_NO),
                ("c@footnote", CountReg::FOOTNOTE_NO),
                ("c@mpfootnote", CountReg::MPFOOTNOTE_NO),
                ("c@enumi", CountReg::ENUM_I),
                ("c@enumii", CountReg::ENUM_II),
                ("c@enumiii", CountReg::ENUM_III),
                ("c@enumiv", CountReg::ENUM_IV),
            ] {
                let id = self.interner.intern(cname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(id, CsBinding::CountDef(creg as u16), true);
                }
            }

            // Common LaTeX spacing factor & kernel helper macros (`\@firstoftwo`, `\@secondoftwo`, `\space`, etc.)
            for (mname, pcount, mbody) in [
                ("arraystretch", 0u8, Self::str_to_other_tokens("1", SourceSpan::default())),
                ("baselinestretch", 0u8, Self::str_to_other_tokens("1", SourceSpan::default())),
                (
                    "@firstoftwo",
                    2u8,
                    vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())],
                ),
                (
                    "@secondoftwo",
                    2u8,
                    vec![Token::new(TokenKind::ParamSlot(2), SourceSpan::default())],
                ),
                (
                    "@firstofone",
                    1u8,
                    vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())],
                ),
                ("@gobble", 1u8, Vec::new()),
                ("@gobbletwo", 2u8, Vec::new()),
                (
                    "space",
                    0u8,
                    vec![Token::new(
                        TokenKind::Char {
                            ch: ' ',
                            cat: CatCode::Space,
                        },
                        SourceSpan::default(),
                    )],
                ),
                ("And", 0u8, vec![
                    Token::new(TokenKind::ControlSeq(self.interner.intern("quad")), SourceSpan::default()),
                ]),
                ("AND", 0u8, vec![
                    Token::new(TokenKind::ControlSeq(self.interner.intern("quad")), SourceSpan::default()),
                ]),
                ("sep", 0u8, Self::str_to_other_tokens(", ", SourceSpan::default())),
                (
                    "enquote",
                    1u8,
                    {
                        let mut v = Self::str_to_other_tokens("\u{201C}", SourceSpan::default());
                        v.push(Token::new(TokenKind::ParamSlot(1), SourceSpan::default()));
                        v.extend(Self::str_to_other_tokens("\u{201D}", SourceSpan::default()));
                        v
                    },
                ),
                ("degree", 0u8, Self::str_to_other_tokens("\u{00B0}", SourceSpan::default())),
                ("textdegree", 0u8, Self::str_to_other_tokens("\u{00B0}", SourceSpan::default())),
                ("celsius", 0u8, Self::str_to_other_tokens("\u{00B0}C", SourceSpan::default())),
                ("micro", 0u8, Self::str_to_other_tokens("\u{00B5}", SourceSpan::default())),
                ("fill", 0u8, Self::str_to_other_tokens("0pt plus 1fill", SourceSpan::default())),
                ("nobreakdash", 0u8, Vec::new()),
                ("at", 0u8, Self::str_to_other_tokens(", ", SourceSpan::default())),
                ("httilde", 0u8, Self::str_to_other_tokens("~", SourceSpan::default())),
                ("lq", 0u8, Self::str_to_other_tokens("`", SourceSpan::default())),
                ("rq", 0u8, Self::str_to_other_tokens("'", SourceSpan::default())),
                ("eg", 0u8, Self::str_to_other_tokens("e.g.", SourceSpan::default())),
                ("ie", 0u8, Self::str_to_other_tokens("i.e.", SourceSpan::default())),
                ("etal", 0u8, Self::str_to_other_tokens("et al.", SourceSpan::default())),
                ("etc", 0u8, Self::str_to_other_tokens("etc.", SourceSpan::default())),
                ("wrt", 0u8, Self::str_to_other_tokens("w.r.t.", SourceSpan::default())),
                ("keywordname", 0u8, Self::str_to_other_tokens("Keywords", SourceSpan::default())),
                (
                    "texorpdfstring",
                    2u8,
                    vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())],
                ),
                ("apj", 0u8, Self::str_to_other_tokens("ApJ", SourceSpan::default())),
                ("apjl", 0u8, Self::str_to_other_tokens("ApJL", SourceSpan::default())),
                ("apjs", 0u8, Self::str_to_other_tokens("ApJS", SourceSpan::default())),
                ("mnras", 0u8, Self::str_to_other_tokens("MNRAS", SourceSpan::default())),
                ("aap", 0u8, Self::str_to_other_tokens("A&A", SourceSpan::default())),
                ("aj", 0u8, Self::str_to_other_tokens("AJ", SourceSpan::default())),
                ("pasp", 0u8, Self::str_to_other_tokens("PASP", SourceSpan::default())),
                ("pasj", 0u8, Self::str_to_other_tokens("PASJ", SourceSpan::default())),
                ("araa", 0u8, Self::str_to_other_tokens("ARA&A", SourceSpan::default())),
                ("jcap", 0u8, Self::str_to_other_tokens("JCAP", SourceSpan::default())),
                ("prd", 0u8, Self::str_to_other_tokens("Phys. Rev. D", SourceSpan::default())),
                ("prl", 0u8, Self::str_to_other_tokens("Phys. Rev. Lett.", SourceSpan::default())),
                ("pra", 0u8, Self::str_to_other_tokens("Phys. Rev. A", SourceSpan::default())),
                ("prb", 0u8, Self::str_to_other_tokens("Phys. Rev. B", SourceSpan::default())),
                ("prc", 0u8, Self::str_to_other_tokens("Phys. Rev. C", SourceSpan::default())),
                ("pre", 0u8, Self::str_to_other_tokens("Phys. Rev. E", SourceSpan::default())),
                ("nat", 0u8, Self::str_to_other_tokens("Nature", SourceSpan::default())),
                ("physrep", 0u8, Self::str_to_other_tokens("Phys. Rep.", SourceSpan::default())),
                ("aapr", 0u8, Self::str_to_other_tokens("A&A Rev.", SourceSpan::default())),
                ("aaps", 0u8, Self::str_to_other_tokens("A&AS", SourceSpan::default())),
                ("solphys", 0u8, Self::str_to_other_tokens("Sol. Phys.", SourceSpan::default())),
                ("ssr", 0u8, Self::str_to_other_tokens("Space Sci. Rev.", SourceSpan::default())),
                ("cjaa", 0u8, Self::str_to_other_tokens("ChJAA", SourceSpan::default())),
                ("jgr", 0u8, Self::str_to_other_tokens("JGR", SourceSpan::default())),
                ("grl", 0u8, Self::str_to_other_tokens("GRL", SourceSpan::default())),
                ("icarus", 0u8, Self::str_to_other_tokens("Icarus", SourceSpan::default())),
                ("planss", 0u8, Self::str_to_other_tokens("Planet. Space Sci.", SourceSpan::default())),
                ("baas", 0u8, Self::str_to_other_tokens("BAAS", SourceSpan::default())),
                ("memras", 0u8, Self::str_to_other_tokens("MmRAS", SourceSpan::default())),
                ("qjras", 0u8, Self::str_to_other_tokens("QJRAS", SourceSpan::default())),
                ("pasa", 0u8, Self::str_to_other_tokens("PASA", SourceSpan::default())),
                ("actaa", 0u8, Self::str_to_other_tokens("Acta Astron.", SourceSpan::default())),
                ("nar", 0u8, Self::str_to_other_tokens("New Astron. Rev.", SourceSpan::default())),
                ("na", 0u8, Self::str_to_other_tokens("New Astron.", SourceSpan::default())),
                ("rmxaa", 0u8, Self::str_to_other_tokens("Rev. Mexicana Astron. Astrofis.", SourceSpan::default())),
                ("procspie", 0u8, Self::str_to_other_tokens("Proc. SPIE", SourceSpan::default())),
                ("jcp", 0u8, Self::str_to_other_tokens("J. Chem. Phys.", SourceSpan::default())),
                ("rmp", 0u8, Self::str_to_other_tokens("Rev. Mod. Phys.", SourceSpan::default())),
                // Control <return> (\^^M) and control <tab> (\^^I) = control <space> (\ ), as in
                // plain.tex line 505 and latex.ltx lines 569-570.
                (
                    "\r",
                    0u8,
                    vec![Token::new(
                        TokenKind::ControlSeq(self.interner.intern(" ")),
                        SourceSpan::default(),
                    )],
                ),
                (
                    "\t",
                    0u8,
                    vec![Token::new(
                        TokenKind::ControlSeq(self.interner.intern(" ")),
                        SourceSpan::default(),
                    )],
                ),
                // LaTeX / Plain TeX kernel constants, NFSS defaults, and localization names
                ("@empty", 0u8, Vec::new()),
                ("empty", 0u8, Vec::new()),
                ("@plus", 0u8, Self::str_to_other_tokens("plus", SourceSpan::default())),
                ("@minus", 0u8, Self::str_to_other_tokens("minus", SourceSpan::default())),
                ("@width", 0u8, Self::str_to_other_tokens("width", SourceSpan::default())),
                ("@height", 0u8, Self::str_to_other_tokens("height", SourceSpan::default())),
                ("@depth", 0u8, Self::str_to_other_tokens("depth", SourceSpan::default())),
                ("m@ne", 0u8, Self::str_to_other_tokens("-1", SourceSpan::default())),
                ("@ptsize", 0u8, Self::str_to_other_tokens("0", SourceSpan::default())),
                ("f@size", 0u8, Self::str_to_other_tokens("10", SourceSpan::default())),
                ("f@baselineskip", 0u8, Self::str_to_other_tokens("12", SourceSpan::default())),
                ("encodingdefault", 0u8, Self::str_to_other_tokens("OT1", SourceSpan::default())),
                ("rmdefault", 0u8, Self::str_to_other_tokens("cmr", SourceSpan::default())),
                ("sfdefault", 0u8, Self::str_to_other_tokens("cmss", SourceSpan::default())),
                ("ttdefault", 0u8, Self::str_to_other_tokens("cmtt", SourceSpan::default())),
                ("bfdefault", 0u8, Self::str_to_other_tokens("bx", SourceSpan::default())),
                ("mddefault", 0u8, Self::str_to_other_tokens("m", SourceSpan::default())),
                ("itdefault", 0u8, Self::str_to_other_tokens("it", SourceSpan::default())),
                ("sldefault", 0u8, Self::str_to_other_tokens("sl", SourceSpan::default())),
                ("scdefault", 0u8, Self::str_to_other_tokens("sc", SourceSpan::default())),
                ("updefault", 0u8, Self::str_to_other_tokens("n", SourceSpan::default())),
                ("familydefault", 0u8, Self::str_to_other_tokens("cmr", SourceSpan::default())),
                ("seriesdefault", 0u8, Self::str_to_other_tokens("m", SourceSpan::default())),
                ("shapedefault", 0u8, Self::str_to_other_tokens("n", SourceSpan::default())),
                ("pgfmathresult", 0u8, Self::str_to_other_tokens("0", SourceSpan::default())),
                ("coordindex", 0u8, Self::str_to_other_tokens("0", SourceSpan::default())),
                ("labelitemi", 0u8, Self::str_to_other_tokens("\u{2022}", SourceSpan::default())),
                ("labelitemii", 0u8, Self::str_to_other_tokens("--", SourceSpan::default())),
                ("labelitemiii", 0u8, Self::str_to_other_tokens("*", SourceSpan::default())),
                ("labelitemiv", 0u8, Self::str_to_other_tokens("\u{00b7}", SourceSpan::default())),
                ("theequation", 0u8, self.tokenize_tex_snippet("\\arabic{equation}", SourceSpan::default())),
                ("thepart", 0u8, self.tokenize_tex_snippet("\\Roman{part}", SourceSpan::default())),
                ("thesection", 0u8, self.tokenize_tex_snippet("\\arabic{section}", SourceSpan::default())),
                ("thesubsection", 0u8, self.tokenize_tex_snippet("\\arabic{section}.\\arabic{subsection}", SourceSpan::default())),
                ("thesubsubsection", 0u8, self.tokenize_tex_snippet("\\arabic{section}.\\arabic{subsection}.\\arabic{subsubsection}", SourceSpan::default())),
                ("thefigure", 0u8, self.tokenize_tex_snippet("\\arabic{figure}", SourceSpan::default())),
                ("thetable", 0u8, self.tokenize_tex_snippet("\\arabic{table}", SourceSpan::default())),
                ("thepage", 0u8, self.tokenize_tex_snippet("\\arabic{page}", SourceSpan::default())),
                ("thefootnote", 0u8, self.tokenize_tex_snippet("\\arabic{footnote}", SourceSpan::default())),
                ("thempfootnote", 0u8, self.tokenize_tex_snippet("\\alph{mpfootnote}", SourceSpan::default())),
                ("theenumi", 0u8, self.tokenize_tex_snippet("\\arabic{enumi}", SourceSpan::default())),
                ("theenumii", 0u8, self.tokenize_tex_snippet("\\alph{enumii}", SourceSpan::default())),
                ("theenumiii", 0u8, self.tokenize_tex_snippet("\\roman{enumiii}", SourceSpan::default())),
                ("theenumiv", 0u8, self.tokenize_tex_snippet("\\Alph{enumiv}", SourceSpan::default())),
                ("figurename", 0u8, Self::str_to_other_tokens("Figure", SourceSpan::default())),
                ("tablename", 0u8, Self::str_to_other_tokens("Table", SourceSpan::default())),
                ("refname", 0u8, Self::str_to_other_tokens("References", SourceSpan::default())),
                ("bibname", 0u8, Self::str_to_other_tokens("Bibliography", SourceSpan::default())),
                ("contentsname", 0u8, Self::str_to_other_tokens("Contents", SourceSpan::default())),
                ("abstractname", 0u8, Self::str_to_other_tokens("Abstract", SourceSpan::default())),
                ("appendixname", 0u8, Self::str_to_other_tokens("Appendix", SourceSpan::default())),
                ("indexname", 0u8, Self::str_to_other_tokens("Index", SourceSpan::default())),
                ("proofname", 0u8, Self::str_to_other_tokens("Proof", SourceSpan::default())),
                ("theoremname", 0u8, Self::str_to_other_tokens("Theorem", SourceSpan::default())),
                ("lemmaname", 0u8, Self::str_to_other_tokens("Lemma", SourceSpan::default())),
                ("propositionname", 0u8, Self::str_to_other_tokens("Proposition", SourceSpan::default())),
                ("corollaryname", 0u8, Self::str_to_other_tokens("Corollary", SourceSpan::default())),
                ("definitionname", 0u8, Self::str_to_other_tokens("Definition", SourceSpan::default())),
                ("remarkname", 0u8, Self::str_to_other_tokens("Remark", SourceSpan::default())),
                ("examplename", 0u8, Self::str_to_other_tokens("Example", SourceSpan::default())),
                ("ackname", 0u8, Self::str_to_other_tokens("Acknowledgments", SourceSpan::default())),
                ("assumptionname", 0u8, Self::str_to_other_tokens("Assumption", SourceSpan::default())),
                ("conditionname", 0u8, Self::str_to_other_tokens("Condition", SourceSpan::default())),
                ("conjecturename", 0u8, Self::str_to_other_tokens("Conjecture", SourceSpan::default())),
                ("rep@title", 0u8, Self::str_to_other_tokens("Theorem", SourceSpan::default())),
                ("@firstpage", 0u8, Self::str_to_other_tokens("1", SourceSpan::default())),
                ("@lastpage", 0u8, Self::str_to_other_tokens("1", SourceSpan::default())),
                (
                    "citeauthoryear",
                    3u8,
                    {
                        let mut v = vec![Token::new(TokenKind::ParamSlot(2), SourceSpan::default())];
                        v.extend(Self::str_to_other_tokens(" (", SourceSpan::default()));
                        v.push(Token::new(TokenKind::ParamSlot(3), SourceSpan::default()));
                        v.extend(Self::str_to_other_tokens(")", SourceSpan::default()));
                        v
                    },
                ),
                ("TO", 0u8, self.tokenize_tex_snippet("\\textbf{to}", SourceSpan::default())),
                ("DOWNTO", 0u8, self.tokenize_tex_snippet("\\textbf{downto}", SourceSpan::default())),
                ("OR", 0u8, self.tokenize_tex_snippet("\\textbf{or}", SourceSpan::default())),
                ("XOR", 0u8, self.tokenize_tex_snippet("\\textbf{xor}", SourceSpan::default())),
                (
                    "dospecials",
                    0u8,
                    self.tokenize_tex_snippet(
                        "\\do\\ \\do\\\\\\do\\{\\do\\}\\do\\$\\do\\&\\do\\#\\do\\^\\do\\_\\do\\%\\do\\~",
                        SourceSpan::default(),
                    ),
                ),
                ("algorithmicrequire", 0u8, Self::str_to_other_tokens("Require:", SourceSpan::default())),
                ("algorithmicensure", 0u8, Self::str_to_other_tokens("Ensure:", SourceSpan::default())),
                ("algorithmicinput", 0u8, Self::str_to_other_tokens("Input:", SourceSpan::default())),
                ("algorithmicoutput", 0u8, Self::str_to_other_tokens("Output:", SourceSpan::default())),
                ("algorithmicdo", 0u8, Self::str_to_other_tokens("do", SourceSpan::default())),
                ("algorithmicthen", 0u8, Self::str_to_other_tokens("then", SourceSpan::default())),
                ("algorithmicelse", 0u8, Self::str_to_other_tokens("else", SourceSpan::default())),
                ("algorithmicif", 0u8, Self::str_to_other_tokens("if", SourceSpan::default())),
                ("algorithmicfor", 0u8, Self::str_to_other_tokens("for", SourceSpan::default())),
                ("algorithmicforall", 0u8, Self::str_to_other_tokens("for all", SourceSpan::default())),
                ("algorithmicwhile", 0u8, Self::str_to_other_tokens("while", SourceSpan::default())),
                ("algorithmicrepeat", 0u8, Self::str_to_other_tokens("repeat", SourceSpan::default())),
                ("algorithmicuntil", 0u8, Self::str_to_other_tokens("until", SourceSpan::default())),
                ("algorithmicreturn", 0u8, Self::str_to_other_tokens("return", SourceSpan::default())),
                ("algorithmicend", 0u8, Self::str_to_other_tokens("end", SourceSpan::default())),
                ("captionsenglish", 0u8, Vec::new()),
                ("natexlab", 1u8, vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())]),
                ("citenamefont", 1u8, vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())]),
                ("bibnamefont", 1u8, vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())]),
                ("bibfnamefont", 1u8, vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())]),
                ("latin", 1u8, vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())]),
                ("href@noop", 2u8, vec![Token::new(TokenKind::ParamSlot(2), SourceSpan::default())]),
                ("doibase", 0u8, Self::str_to_other_tokens("http://dx.doi.org/", SourceSpan::default())),
                (
                    "Eprint",
                    0u8,
                    vec![Token::new(
                        TokenKind::ControlSeq(self.interner.intern("href")),
                        SourceSpan::default(),
                    )],
                ),
                ("BibitemOpen", 0u8, Vec::new()),
                ("bibitemStop", 0u8, Vec::new()),
                (
                    "bibitemNoStop",
                    0u8,
                    vec![
                        Token::new(
                            TokenKind::Char {
                                ch: '.',
                                cat: CatCode::Other,
                            },
                            SourceSpan::default(),
                        ),
                        Token::new(
                            TokenKind::Char {
                                ch: ' ',
                                cat: CatCode::Space,
                            },
                            SourceSpan::default(),
                        ),
                    ],
                ),
                ("EOS", 0u8, Vec::new()),
                (
                    "BibitemShut",
                    1u8,
                    {
                        let mut v = vec![Token::new(
                            TokenKind::ControlSeq(self.interner.intern("csname")),
                            SourceSpan::default(),
                        )];
                        v.extend(Self::str_to_other_tokens("bibitem", SourceSpan::default()));
                        v.push(Token::new(TokenKind::ParamSlot(1), SourceSpan::default()));
                        v.push(Token::new(
                            TokenKind::ControlSeq(self.interner.intern("endcsname")),
                            SourceSpan::default(),
                        ));
                        v
                    },
                ),
                ("showarticletitle", 1u8, vec![Token::new(TokenKind::ParamSlot(1), SourceSpan::default())]),
                (
                    "MR",
                    1u8,
                    {
                        let mut v = Self::str_to_other_tokens("MR ", SourceSpan::default());
                        v.push(Token::new(TokenKind::ParamSlot(1), SourceSpan::default()));
                        v
                    },
                ),
                ("aplett", 0u8, Self::str_to_other_tokens("Astrophys. Lett.", SourceSpan::default())),
                ("apspr", 0u8, Self::str_to_other_tokens("Astrophys. Space Phys. Res.", SourceSpan::default())),
                ("bain", 0u8, Self::str_to_other_tokens("Bull. Astron. Inst. Netherlands", SourceSpan::default())),
                ("fcp", 0u8, Self::str_to_other_tokens("Fund. Cosmic Phys.", SourceSpan::default())),
                ("gca", 0u8, Self::str_to_other_tokens("Geochim. Cosmochim. Acta", SourceSpan::default())),
                ("grl", 0u8, Self::str_to_other_tokens("Geophys. Res. Lett.", SourceSpan::default())),
                ("jcp", 0u8, Self::str_to_other_tokens("J. Chem. Phys.", SourceSpan::default())),
                ("jgr", 0u8, Self::str_to_other_tokens("J. Geophys. Res.", SourceSpan::default())),
                ("jqsrt", 0u8, Self::str_to_other_tokens("JQSRT", SourceSpan::default())),
                ("memsai", 0u8, Self::str_to_other_tokens("Mem. Soc. Astron. Italiana", SourceSpan::default())),
                ("nphysa", 0u8, Self::str_to_other_tokens("Nucl. Phys. A", SourceSpan::default())),
                ("physscr", 0u8, Self::str_to_other_tokens("Phys. Scr", SourceSpan::default())),
                ("planss", 0u8, Self::str_to_other_tokens("Planet. Space Sci.", SourceSpan::default())),
                ("procspie", 0u8, Self::str_to_other_tokens("Proc. SPIE", SourceSpan::default())),
                ("sovast", 0u8, Self::str_to_other_tokens("Soviet Ast.", SourceSpan::default())),
                ("jcap", 0u8, Self::str_to_other_tokens("JCAP", SourceSpan::default())),
                ("nar", 0u8, Self::str_to_other_tokens("New A Rev.", SourceSpan::default())),
                ("icarus", 0u8, Self::str_to_other_tokens("Icarus", SourceSpan::default())),
                ("actaa", 0u8, Self::str_to_other_tokens("Acta Astron.", SourceSpan::default())),
                ("rmxaa", 0u8, Self::str_to_other_tokens("Rev. Mexicana Astron. Astrofis.", SourceSpan::default())),
                ("psj", 0u8, Self::str_to_other_tokens("Planet. Sci. J.", SourceSpan::default())),
            ] {
                let id = self.interner.intern(mname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    let mid = self.macros.alloc(MacroDef {
                        name: id,
                        param_count: pcount,
                        prefix_tokens: Vec::new(),
                        param_delimiters: vec![Vec::new(); pcount as usize],
                        optional_default: None,
                        long: !matches!(mname, "@empty" | "empty"),
                        outer: false,
                        protected: false,
                        body: mbody,
                    });
                    self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
                }
            }

            // Bind pure math symbols (`fontmath.ltx`, `amsmath.sty`, `amssymb.sty`) and native math
            // commands in Eqtb when not already bound by a loaded `.rtexfmt`, so moving arguments
            // (`\section{$\alpha$}`, `\author{A$^\dagger$}`, `\footnote{$x \in X$}`) and `\let`
            // aliases (`\let\eps\varepsilon`) never fail with `Undefined control sequence`.
            for &(sname, mc) in crate::math_symbols::MATH_SYMBOLS
                .iter()
                .chain(crate::math_symbols::AMS_MATH_SYMBOLS.iter())
            {
                if matches!(sname, "colon" | "hbar" | "not" | "square") {
                    continue;
                }
                let id = self.interner.intern(sname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(id, CsBinding::MathCharDef(mc), true);
                }
            }
            for &mname in NATIVE_MATH_NAMES {
                let id = self.interner.intern(mname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(
                        id,
                        CsBinding::Primitive(PrimId::NativeMathCmd as u16),
                        true,
                    );
                }
            }
            for &(aname, _) in crate::math_symbols::MATH_ACCENTS {
                let id = self.interner.intern(aname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(
                        id,
                        CsBinding::Primitive(PrimId::NativeMathCmd as u16),
                        true,
                    );
                }
            }
            for &(dname, _) in crate::math_symbols::MATH_DELIMITERS {
                let id = self.interner.intern(dname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(
                        id,
                        CsBinding::Primitive(PrimId::NativeMathCmd as u16),
                        true,
                    );
                }
            }

            // Plain TeX / LaTeX preallocated registers, character defs, and group aliases
            for (bname, bval) in [
                ("bgroup", CsBinding::LetChar('{', CatCode::BeginGroup)),
                ("egroup", CsBinding::LetChar('}', CatCode::EndGroup)),
                ("sp", CsBinding::LetChar('^', CatCode::Superscript)),
                ("sb", CsBinding::LetChar('_', CatCode::Subscript)),
                ("endgraf", CsBinding::Primitive(PrimId::Par as u16)),
                ("endline", CsBinding::Primitive(PrimId::Cr as u16)),
                ("do", CsBinding::Primitive(PrimId::Relax as u16)),
                ("active", CsBinding::CharDef(13)),
                ("@ne", CsBinding::CharDef(1)),
                ("tw@", CsBinding::CharDef(2)),
                ("thr@@", CsBinding::CharDef(3)),
                ("sixt@@n", CsBinding::CharDef(16)),
                ("@cclv", CsBinding::CharDef(255)),
                ("@cclvi", CsBinding::MathCharDef(256)),
                ("@m", CsBinding::MathCharDef(1000)),
                ("@M", CsBinding::MathCharDef(10000)),
                ("@MM", CsBinding::MathCharDef(20000)),
                ("@m", CsBinding::MathCharDef(1000)),
                ("@Mi", CsBinding::MathCharDef(10001)),
                ("@Mii", CsBinding::MathCharDef(10002)),
                ("@Miii", CsBinding::MathCharDef(10003)),
                ("@Miv", CsBinding::MathCharDef(10004)),
                ("sixt@@n", CsBinding::CharDef(16)),
                ("@cclv", CsBinding::CharDef(255)),
                ("@cclvi", CsBinding::CharDef(256)),
                ("footins", CsBinding::CharDef(254)),
                ("topins", CsBinding::CharDef(253)),
                ("voidb@x", CsBinding::CharDef(BoxReg::LATEX_VOID_BOX as u16)),
                ("strutbox", CsBinding::CharDef(BoxReg::LATEX_STRUT_BOX as u16)),
                ("@tempboxa", CsBinding::CharDef(BoxReg::LATEX_TEMPBOX_A as u16)),
                ("@tempboxb", CsBinding::CharDef(BoxReg::LATEX_TEMPBOX_B as u16)),
                ("rootbox", CsBinding::CharDef(BoxReg::LATEX_ROOT_BOX as u16)),
                ("tmpbox", CsBinding::CharDef(BoxReg::LATEX_TMP_BOX as u16)),
                ("@let@token", CsBinding::Primitive(PrimId::Relax as u16)),
                ("interfootnotelinepenalty", CsBinding::CountDef(CountReg::LATEX_INTERFOOTNOTELINE_PENALTY as u16)),
                ("count@", CsBinding::CountDef(CountReg::LATEX_COUNT_AT as u16)),
                ("@tempcnta", CsBinding::CountDef(CountReg::LATEX_TEMPCNT_A as u16)),
                ("@tempcntb", CsBinding::CountDef(CountReg::LATEX_TEMPCNT_B as u16)),
                ("@tempcntc", CsBinding::CountDef(CountReg::LATEX_TEMPCNT_C as u16)),
                ("mscount", CsBinding::CountDef(CountReg::LATEX_MSCOUNT as u16)),
                ("maxdimen", CsBinding::DimenDef(DimenReg::LATEX_MAXDIMEN as u16)),
                ("z@", CsBinding::DimenDef(DimenReg::LATEX_ZERO_DIMEN as u16)),
                ("normallineskiplimit", CsBinding::DimenDef(DimenReg::LATEX_NORMALLINESKIPLIMIT as u16)),
                ("p@", CsBinding::DimenDef(DimenReg::LATEX_ONE_PT as u16)),
                ("jot", CsBinding::DimenDef(DimenReg::LATEX_JOT as u16)),
                ("arrayrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ARRAYRULEWIDTH as u16)),
                ("colrulewidth", CsBinding::DimenDef(DimenReg::LATEX_COLRULEWIDTH as u16)),
                ("dimen@", CsBinding::DimenDef(DimenReg::LATEX_DIMEN_AT as u16)),
                ("dimen@i", CsBinding::DimenDef(DimenReg::LATEX_DIMEN_AT_I as u16)),
                ("dimen@ii", CsBinding::DimenDef(DimenReg::LATEX_DIMEN_AT_II as u16)),
                ("@tempdima", CsBinding::DimenDef(DimenReg::LATEX_TEMPDIM_A as u16)),
                ("@tempdimb", CsBinding::DimenDef(DimenReg::LATEX_TEMPDIM_B as u16)),
                ("@tempdimc", CsBinding::DimenDef(DimenReg::LATEX_TEMPDIM_C as u16)),
                ("epsfxsize", CsBinding::DimenDef(DimenReg::EPSF_XSIZE as u16)),
                ("epsfysize", CsBinding::DimenDef(DimenReg::EPSF_YSIZE as u16)),
                ("epsftsize", CsBinding::DimenDef(DimenReg::EPSF_TSIZE as u16)),
                ("epsfrsize", CsBinding::DimenDef(DimenReg::EPSF_RSIZE as u16)),
                ("epsfframemargin", CsBinding::DimenDef(DimenReg::EPSF_FRAMEMARGIN as u16)),
                ("epsfframethickness", CsBinding::DimenDef(DimenReg::EPSF_FRAMETHICKNESS as u16)),
                ("FBwidth", CsBinding::DimenDef(DimenReg::LATEX_FBWIDTH as u16)),
                ("z@skip", CsBinding::SkipDef(SkipReg::LATEX_ZERO_SKIP as u16)),
                ("smallskipamount", CsBinding::SkipDef(SkipReg::LATEX_SMALLSKIP_AMOUNT as u16)),
                ("medskipamount", CsBinding::SkipDef(SkipReg::LATEX_MEDSKIP_AMOUNT as u16)),
                ("bigskipamount", CsBinding::SkipDef(SkipReg::LATEX_BIGSKIP_AMOUNT as u16)),
                ("normalbaselineskip", CsBinding::SkipDef(SkipReg::LATEX_NORMALBASELINESKIP as u16)),
                ("normallineskip", CsBinding::SkipDef(SkipReg::LATEX_NORMALLINESKIP as u16)),
                ("hideskip", CsBinding::SkipDef(SkipReg::LATEX_HIDESKIP as u16)),
                ("skip@", CsBinding::SkipDef(SkipReg::LATEX_SKIP_AT as u16)),
                ("@tempskipa", CsBinding::SkipDef(SkipReg::LATEX_TEMPSKIP_A as u16)),
                ("@tempskipb", CsBinding::SkipDef(SkipReg::LATEX_TEMPSKIP_B as u16)),
                ("@tempskipc", CsBinding::SkipDef(SkipReg::LATEX_TEMPSKIP_C as u16)),
                ("muskip@", CsBinding::MuskipDef(MuskipReg::LATEX_MUSKIP_AT as u16)),
                ("toks@", CsBinding::ToksDef(ToksReg::LATEX_TOKS_AT as u16)),
                ("@temptokena", CsBinding::ToksDef(ToksReg::LATEX_TEMPTOKEN_A as u16)),
                ("@temptokenb", CsBinding::ToksDef(ToksReg::LATEX_TEMPTOKEN_B as u16)),
                ("headline", CsBinding::ToksDef(ToksReg::LATEX_HEADLINE as u16)),
                ("footline", CsBinding::ToksDef(ToksReg::LATEX_FOOTLINE as u16)),
                ("aclfinaltrue", CsBinding::Primitive(PrimId::Relax as u16)),
                ("icbfinalcopy", CsBinding::Primitive(PrimId::Relax as u16)),
                ("draftfalse", CsBinding::Primitive(PrimId::Relax as u16)),
                ("mathalpha", CsBinding::CharDef(7)),
                ("reset@font", CsBinding::Primitive(PrimId::SwitchRm as u16)),
                ("fnmsep", CsBinding::LetChar(',', CatCode::Other)),
                ("headrulewidth", CsBinding::DimenDef(DimenReg::LATEX_HEADRULEWIDTH as u16)),
                ("footrulewidth", CsBinding::DimenDef(DimenReg::LATEX_FOOTRULEWIDTH as u16)),
                ("pgfplotbarwidth", CsBinding::DimenDef(DimenReg::LATEX_PGFPLOTBARWIDTH as u16)),
                ("ifbtasfinal", CsBinding::Primitive(PrimId::IfTrue as u16)),
            ] {
                let id = self.interner.intern(bname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(id, bval, true);
                }
            }

            // Initialize 10pt standard `article` / kernel / package defaults measured from `pdflatex`.
            // Note: `LATEX_ODDSIDEMARGIN` and `LATEX_TOPMARGIN` stay 0 until `apply_latex_class_lengths`
            // runs, because `geometry.rs` treats non-zero values there as explicit preamble overrides.
            self.init_latex_10pt_defaults();
        }
    }

    fn init_latex_10pt_defaults(&mut self) {
        let sp = Scaled::from_sp;
        let pt = Scaled::from_pt_int;
        let glue = |w: i32, st: i32, sh: i32| {
            GlueSpec::new(Scaled::from_sp(w), Scaled::from_sp(st), Scaled::from_sp(sh))
        };
        const PT_SP: i32 = 65_536;

        // Standard LaTeX & package 10pt dimensions (exact sp measured from pdfTeX / size10.clo)
        self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, pt(345), true);
        self.eqtb.set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, pt(62), true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADHEIGHT, pt(12), true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADSEP, pt(25), true);
        self.eqtb.set_dimen(DimenReg::LATEX_FOOTSKIP, pt(30), true);
        self.eqtb.set_dimen(DimenReg::LATEX_DOUBLERULESEP, pt(2), true);
        self.eqtb.set_dimen(DimenReg::LATEX_EXTRAROWHEIGHT, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARWIDTH, pt(65), true);
        self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARSEP, pt(11), true);
        self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARPUSH, pt(5), true);
        self.eqtb.set_dimen(DimenReg::LATEX_UNITLENGTH, Scaled::ONE_PT, true);
        self.eqtb.set_dimen(DimenReg::LATEX_LABELWIDTH, sp(1_310_722), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LABELSEP, pt(5), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGIN, sp(1_638_402), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINI, sp(1_638_402), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINII, pt(22), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINIII, sp(1_225_521), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINIV, sp(1_114_111), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINV, sp(655_361), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINVI, sp(655_361), true);
        self.eqtb.set_dimen(DimenReg::LATEX_RIGHTMARGIN, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_LISTPARINDENT, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_ITEMINDENT, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_FOOTNOTESEP, sp(435_814), true);
        self.eqtb.set_dimen(DimenReg::LATEX_BIBINDENT, sp(983_041), true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEAVYRULEWIDTH, sp(52_430), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LIGHTRULEWIDTH, sp(32_770), true);
        self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULEWIDTH, sp(19_660), true);
        self.eqtb.set_dimen(DimenReg::LATEX_ABOVERULESEP, sp(112_865), true);
        self.eqtb.set_dimen(DimenReg::LATEX_BELOWRULESEP, sp(183_407), true);
        self.eqtb.set_dimen(DimenReg::LATEX_ABOVETOPSEP, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_BELOWBOTTOMSEP, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_DEFAULTADDSPACE, pt(5), true);
        self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULESEP, pt(2), true);
        self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULEKERN, pt(5), true);
        self.eqtb.set_dimen(DimenReg::LATEX_LTCAPWIDTH, sp(18_945_146), true); // 4in
        self.eqtb.set_dimen(DimenReg::LATEX_ULDEPTH, Scaled::MAX_DIMEN, true);
        self.eqtb.set_dimen(DimenReg::LATEX_ALG_THISTLM, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_XYMATRIXCOLSEP, pt(24), true); // 2pc
        self.eqtb.set_dimen(DimenReg::LATEX_XYMATRIXROWSEP, pt(24), true); // 2pc
        self.eqtb.set_dimen(DimenReg::LATEX_NORMALLINESKIPLIMIT, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_COLRULEWIDTH, sp(26_214), true); // 0.4pt
        self.eqtb.set_dimen(DimenReg::LATEX_FBWIDTH, pt(345), true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADRULEWIDTH, sp(26_214), true); // 0.4pt
        self.eqtb.set_dimen(DimenReg::LATEX_FOOTRULEWIDTH, Scaled::ZERO, true);
        self.eqtb.set_dimen(DimenReg::LATEX_PGFPLOTBARWIDTH, pt(3), true);

        // Standard LaTeX & package 10pt skips
        self.eqtb.set_skip(SkipReg::LATEX_FLOATSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_TEXTFLOATSEP, glue(20 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_INTEXTSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_DBLFLOATSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_DBLTEXTFLOATSEP, glue(20 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_ABOVECAPTIONSKIP, GlueSpec::fixed(pt(10)), true);
        self.eqtb.set_skip(SkipReg::LATEX_BELOWCAPTIONSKIP, GlueSpec::ZERO, true);
        self.eqtb.set_skip(SkipReg::LATEX_ITEMSEP, glue(4 * PT_SP, 2 * PT_SP, PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_TOPSEP, glue(8 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_PARTOPSEP, glue(2 * PT_SP, PT_SP, PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_PARSEP, glue(4 * PT_SP, 2 * PT_SP, PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_BIBSEP, glue(8 * PT_SP, 4 * PT_SP, 2 * PT_SP), true);
        self.eqtb.set_skip(SkipReg::LATEX_BIBHANG, GlueSpec::fixed(sp(655_361)), true);
        self.eqtb.set_skip(SkipReg::LATEX_ALGORITHMICINDENT, GlueSpec::fixed(sp(655_361)), true);
        self.eqtb.set_skip(SkipReg::LATEX_HEADWIDTH, GlueSpec::fixed(pt(345)), true);
        self.eqtb.set_skip(SkipReg::LATEX_NORMALBASELINESKIP, GlueSpec::fixed(pt(12)), true);
        self.eqtb.set_skip(SkipReg::LATEX_NORMALLINESKIP, GlueSpec::fixed(Scaled::ONE_PT), true);
        self.eqtb.set_skip(
            SkipReg::LATEX_HIDESKIP,
            GlueSpec {
                width: pt(-1000),
                stretch: Scaled::ONE_PT,
                stretch_order: GlueOrder::Fill,
                shrink: Scaled::ZERO,
                shrink_order: GlueOrder::Normal,
            },
            true,
        );

        // Standard LaTeX integer parameters & class counters (`article.cls` / `latex.ltx`)
        self.eqtb.set_count(CountReg::LATEX_INTERDISPLAYLINE_PENALTY, 100, true);
        self.eqtb.set_count(CountReg::LATEX_INTERFOOTNOTELINE_PENALTY, 100, true);
        self.eqtb.set_count(CountReg::LATEX_SECNUMDEPTH, 3, true);
        self.eqtb.set_count(CountReg::LATEX_TOCDEPTH, 3, true);
        self.eqtb.set_count(CountReg::LATEX_BOTTOMNUMBER, 1, true);
        self.eqtb.set_count(CountReg::LATEX_TOPNUMBER, 2, true);
        self.eqtb.set_count(CountReg::LATEX_TOTALNUMBER, 3, true);
        self.eqtb.set_count(CountReg::LATEX_DBLTOPNUMBER, 2, true);
    }

    /// Idempotently applies `size10.clo` / `size11.clo` / `size12.clo` + `article.cls` list,
    /// float, footnote, and rule lengths/skips according to `CountReg::CLASS_PT` (and
    /// `CountReg::COLUMN_COUNT`), using exact scaled-point values measured from `pdflatex`,
    /// without overwriting `ClassProfile` page margins (`\oddsidemargin`, `\topmargin`, etc.).
    pub(in crate::vm) fn apply_latex_class_lengths(&mut self) {
        let sp = Scaled::from_sp;
        let pt = Scaled::from_pt_int;
        let glue = |w: i32, st: i32, sh: i32| {
            GlueSpec::new(Scaled::from_sp(w), Scaled::from_sp(st), Scaled::from_sp(sh))
        };
        const PT_SP: i32 = 65_536;
        const HALF_PT: i32 = 32_768;

        let class_pt = self.eqtb.count(CountReg::CLASS_PT);
        let twocol = self.eqtb.count(CountReg::COLUMN_COUNT) >= 2;

        self.eqtb.set_dimen(DimenReg::LATEX_HEADHEIGHT, pt(12), true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADSEP, pt(25), true);
        self.eqtb.set_dimen(DimenReg::LATEX_FOOTSKIP, pt(30), true);

        match class_pt {
            11 => {
                let (odd, even) = if twocol { (0, 0) } else { (54, 55) };
                self.eqtb.set_dimen(DimenReg::LATEX_ODDSIDEMARGIN, pt(odd), true);
                self.eqtb.set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, pt(even), true);
                self.eqtb.set_dimen(DimenReg::LATEX_TOPMARGIN, pt(21), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARWIDTH, pt(if twocol { 4 } else { 59 }), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARSEP, pt(10), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARPUSH, pt(5), true);
                self.eqtb.set_dimen(DimenReg::LATEX_FOOTNOTESEP, sp(504_627), true);
                self.eqtb.set_dimen(DimenReg::LATEX_BIBINDENT, sp(1_076_431), true);
                let lmi = if twocol { 1_435_242 } else { 1_794_052 };
                let ls = 358_810;
                self.eqtb.set_dimen(DimenReg::LATEX_LABELSEP, sp(ls), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINI, sp(lmi), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGIN, sp(lmi), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LABELWIDTH, sp(lmi - ls), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINII, sp(1_578_764), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINIII, sp(1_341_947), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINIV, sp(1_219_953), true);
                let lmv = if twocol { 358_810 } else { 717_621 };
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINV, sp(lmv), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINVI, sp(lmv), true);
                self.eqtb.set_dimen(DimenReg::LATEX_HEAVYRULEWIDTH, sp(57_410), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LIGHTRULEWIDTH, sp(35_883), true);
                self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULEWIDTH, sp(21_527), true);
                self.eqtb.set_dimen(DimenReg::LATEX_ABOVERULESEP, sp(123_587), true);
                self.eqtb.set_dimen(DimenReg::LATEX_BELOWRULESEP, sp(200_831), true);
                self.eqtb.set_dimen(DimenReg::LATEX_DEFAULTADDSPACE, sp(358_810), true);
                self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULEKERN, sp(358_810), true);
                self.eqtb.set_skip(SkipReg::LATEX_NORMALBASELINESKIP, GlueSpec::fixed(Scaled::from_pt_f64(13.6)), true);
                self.eqtb.set_skip(SkipReg::LATEX_FLOATSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_TEXTFLOATSEP, glue(20 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_INTEXTSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_DBLFLOATSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_DBLTEXTFLOATSEP, glue(20 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_TOPSEP, glue(9 * PT_SP, 3 * PT_SP, 5 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_PARTOPSEP, glue(3 * PT_SP, PT_SP, PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_PARSEP, glue(4 * PT_SP + HALF_PT, 2 * PT_SP, PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_ITEMSEP, glue(4 * PT_SP + HALF_PT, 2 * PT_SP, PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_BIBSEP, glue(9 * PT_SP, 4 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_BIBHANG, GlueSpec::fixed(sp(717_621)), true);
                self.eqtb.set_skip(SkipReg::LATEX_ALGORITHMICINDENT, GlueSpec::fixed(sp(717_621)), true);
            }
            12 => {
                let (odd, even) = if twocol { (0, 0) } else { (39, 40) };
                self.eqtb.set_dimen(DimenReg::LATEX_ODDSIDEMARGIN, pt(odd), true);
                self.eqtb.set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, pt(even), true);
                self.eqtb.set_dimen(DimenReg::LATEX_TOPMARGIN, pt(17), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARWIDTH, pt(if twocol { 4 } else { 44 }), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARSEP, pt(10), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARPUSH, pt(7), true);
                self.eqtb.set_dimen(DimenReg::LATEX_FOOTNOTESEP, sp(550_502), true);
                self.eqtb.set_dimen(DimenReg::LATEX_BIBINDENT, sp(1_155_060), true);
                let lmi = if twocol { 1_540_080 } else { 1_925_100 };
                let ls = 385_020;
                self.eqtb.set_dimen(DimenReg::LATEX_LABELSEP, sp(ls), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINI, sp(lmi), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGIN, sp(lmi), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LABELWIDTH, sp(lmi - ls), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINII, sp(1_694_085), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINIII, sp(1_439_971), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINIV, sp(1_309_065), true);
                let lmv = if twocol { 385_020 } else { 770_040 };
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINV, sp(lmv), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINVI, sp(lmv), true);
                self.eqtb.set_dimen(DimenReg::LATEX_HEAVYRULEWIDTH, sp(61_604), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LIGHTRULEWIDTH, sp(38_504), true);
                self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULEWIDTH, sp(23_100), true);
                self.eqtb.set_dimen(DimenReg::LATEX_ABOVERULESEP, sp(135_439), true);
                self.eqtb.set_dimen(DimenReg::LATEX_BELOWRULESEP, sp(220_089), true);
                self.eqtb.set_dimen(DimenReg::LATEX_DEFAULTADDSPACE, sp(385_020), true);
                self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULEKERN, sp(385_020), true);
                self.eqtb.set_skip(SkipReg::LATEX_NORMALBASELINESKIP, GlueSpec::fixed(Scaled::from_pt_f64(14.5)), true);
                self.eqtb.set_skip(SkipReg::LATEX_FLOATSEP, glue(12 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_TEXTFLOATSEP, glue(20 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_INTEXTSEP, glue(14 * PT_SP, 4 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_DBLFLOATSEP, glue(14 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_DBLTEXTFLOATSEP, glue(20 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_TOPSEP, glue(10 * PT_SP, 4 * PT_SP, 6 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_PARTOPSEP, glue(3 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_PARSEP, glue(5 * PT_SP, 2 * PT_SP + HALF_PT, PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_ITEMSEP, glue(5 * PT_SP, 2 * PT_SP + HALF_PT, PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_BIBSEP, glue(10 * PT_SP, 5 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_BIBHANG, GlueSpec::fixed(sp(770_040)), true);
                self.eqtb.set_skip(SkipReg::LATEX_ALGORITHMICINDENT, GlueSpec::fixed(sp(770_040)), true);
            }
            _ => {
                let (odd, even) = if twocol { (0, 0) } else { (62, 62) };
                self.eqtb.set_dimen(DimenReg::LATEX_ODDSIDEMARGIN, pt(odd), true);
                self.eqtb.set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, pt(even), true);
                self.eqtb.set_dimen(DimenReg::LATEX_TOPMARGIN, pt(16), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARWIDTH, pt(if twocol { 4 } else { 65 }), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARSEP, pt(if twocol { 10 } else { 11 }), true);
                self.eqtb.set_dimen(DimenReg::LATEX_MARGINPARPUSH, pt(5), true);
                self.eqtb.set_dimen(DimenReg::LATEX_FOOTNOTESEP, sp(435_814), true);
                self.eqtb.set_dimen(DimenReg::LATEX_BIBINDENT, sp(983_041), true);
                let lmi = if twocol { 1_310_722 } else { 1_638_402 };
                let ls = 5 * PT_SP;
                self.eqtb.set_dimen(DimenReg::LATEX_LABELSEP, sp(ls), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINI, sp(lmi), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGIN, sp(lmi), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LABELWIDTH, sp(lmi - ls), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINII, pt(22), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINIII, sp(1_225_521), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINIV, sp(1_114_111), true);
                let lmv = if twocol { 5 * PT_SP } else { 655_361 };
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINV, sp(lmv), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LEFTMARGINVI, sp(lmv), true);
                self.eqtb.set_dimen(DimenReg::LATEX_HEAVYRULEWIDTH, sp(52_430), true);
                self.eqtb.set_dimen(DimenReg::LATEX_LIGHTRULEWIDTH, sp(32_770), true);
                self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULEWIDTH, sp(19_660), true);
                self.eqtb.set_dimen(DimenReg::LATEX_ABOVERULESEP, sp(112_865), true);
                self.eqtb.set_dimen(DimenReg::LATEX_BELOWRULESEP, sp(183_407), true);
                self.eqtb.set_dimen(DimenReg::LATEX_DEFAULTADDSPACE, pt(5), true);
                self.eqtb.set_dimen(DimenReg::LATEX_CMIDRULEKERN, pt(5), true);
                self.eqtb.set_skip(SkipReg::LATEX_NORMALBASELINESKIP, GlueSpec::fixed(pt(12)), true);
                self.eqtb.set_skip(SkipReg::LATEX_FLOATSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_TEXTFLOATSEP, glue(20 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_INTEXTSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_DBLFLOATSEP, glue(12 * PT_SP, 2 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_DBLTEXTFLOATSEP, glue(20 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_TOPSEP, glue(8 * PT_SP, 2 * PT_SP, 4 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_PARTOPSEP, glue(2 * PT_SP, PT_SP, PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_PARSEP, glue(4 * PT_SP, 2 * PT_SP, PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_ITEMSEP, glue(4 * PT_SP, 2 * PT_SP, PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_BIBSEP, glue(8 * PT_SP, 4 * PT_SP, 2 * PT_SP), true);
                self.eqtb.set_skip(SkipReg::LATEX_BIBHANG, GlueSpec::fixed(sp(655_361)), true);
                self.eqtb.set_skip(SkipReg::LATEX_ALGORITHMICINDENT, GlueSpec::fixed(sp(655_361)), true);
            }
        }

        let hsize = self.eqtb.dimen(DimenReg::HSIZE);
        if hsize.sp() > 0 {
            self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, hsize, true);
        }
        let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
        if full_tw.sp() > 0 {
            self.eqtb.set_skip(SkipReg::LATEX_HEADWIDTH, GlueSpec::fixed(full_tw), true);
            self.eqtb.set_dimen(DimenReg::LATEX_FBWIDTH, full_tw, true);
        }
    }

    /// Packages whose commands the built-in LaTeX layer implements (fully or in part).
    pub(in crate::vm) fn is_emulated_package(name: &str) -> bool {
        matches!(
            name,
            "amsmath"
                | "amssymb"
                | "amsthm"
                | "amsfonts"
                | "mathtools"
                | "bm"
                | "bbm"
                | "dsfont"
                | "mathrsfs"
                | "rsfso"
                | "latexsym"
                | "booktabs"
                | "multirow"
                | "array"
                | "tabularx"
                | "longtable"
                | "makecell"
                | "colortbl"
                | "dcolumn"
                | "threeparttable"
                | "graphicx"
                | "graphics"
                | "epsfig"
                | "epstopdf"
                | "xcolor"
                | "color"
                | "hyperref"
                | "cleveref"
                | "url"
                | "cite"
                | "natbib"
                | "geometry"
                | "fullpage"
                | "microtype"
                | "times"
                | "mathptmx"
                | "newtxtext"
                | "newtxmath"
                | "ptm"
                | "helvet"
                | "courier"
                | "palatino"
                | "mathpazo"
                | "siunitx"
                | "units"
                | "nicefrac"
                | "xfrac"
                | "algorithm"
                | "algorithmic"
                | "algpseudocode"
                | "algorithmicx"
                | "algorithm2e"
                | "listings"
                | "tikz"
                | "pgfplots"
                | "physics"
                | "braket"
                | "inputenc"
                | "fontenc"
                | "textcomp"
                | "babel"
                | "lmodern"
                | "verbatim"
                | "fancyvrb"
                | "comment"
                | "caption"
                | "subcaption"
                | "subfigure"
                | "subfig"
                | "float"
                | "floatpag"
                | "everysel"
                | "layout"
                | "placeins"
                | "afterpage"
                | "rotating"
                | "pdflscape"
                | "enumitem"
                | "enumerate"
                | "xspace"
                | "setspace"
                | "ulem"
                | "soul"
                | "authblk"
                | "ifpdf"
                | "ifxetex"
                | "ifluatex"
                | "ifthen"
                | "etoolbox"
                | "xparse"
                | "calc"
                | "balance"
                | "flushend"
                | "dblfloatfix"
                | "stfloats"
                | "fixltx2e"
                | "footmisc"
                | "footnote"
                | "wrapfig"
                | "multicol"
                | "todonotes"
                | "lipsum"
                | "amscd"
                | "lineno"
                | "paralist"
                | "adjustbox"
                | "stmaryrd"
                | "spconf"
                | "appendix"
                | "gensymb"
                | "amstext"
                | "amsbsy"
                | "framed"
                | "csquotes"
                | "cancel"
                | "slashed"
                | "pdfpages"
                | "pifont"
                | "hhline"
                | "txfonts"
                | "pxfonts"
                | "blindtext"
                | "makeidx"
                | "upgreek"
                | "lscape"
                | "cases"
                | "indentfirst"
                | "bbold"
                | "epsf"
                | "psfrag"
                | "relsize"
                | "wasysym"
                | "arydshln"
                | "tikz-cd"
                | "fix-cm"
                | "titlesec"
                | "pgf"
                | "ragged2e"
                | "mathabx"
                | "euscript"
                | "acronym"
                | "glossaries"
                | "import"
                | "sidecap"
                | "overpic"
                | "thm-restate"
                | "thmtools"
                | "empheq"
                | "breqn"
                | "filecontents"
                | "CJK"
                | "CJKutf8"
                | "xy"
                | "jmlr2e"
                | "jcappub"
                | "jheppub"
                | "biblatex"
                | "doi"
                | "orcidlink"
                | "eucal"
                | "amsopn"
                | "mdframed"
                | "tabu"
                | "floatrow"
                | "breakurl"
                | "commath"
                | "changepage"
                | "tablefootnote"
                | "parskip"
                | "ae"
                | "aecompl"
                | "grffile"
                | "accents"
                | "pbox"
                | "hyphenat"
                | "etex"
                | "esint"
                | "tcolorbox"
                | "diagbox"
                | "slashbox"
                | "pdfsync"
                | "arxiv"
                | "amsxtra"
                | "tocbibind"
                | "standalone"
                | "pgfplotstable"
                | "extarrows"
                | "theorem"
                | "xifthen"
                | "twoopt"
                | "nth"
                | "chngcntr"
                | "capt-of"
                | "xypic"
                | "fancybox"
                | "ntheorem"
                | "tabulary"
                | "scalerel"
                | "stackengine"
                | "alltt"
                | "cuted"
                | "esvect"
                | "centernot"
                | "pstricks"
                | "mwe"
                | "iopams"
                | "setstack"
                | "extsizes"
                | "droidsans"
                | "charter"
                | "fnpos"
                | "overcite"
                | "mcite"
                | "sectsty"
                | "varwidth"
                | "boxedminipage"
                | "amsrefs"
                | "subfiles"
                | "bookmark"
                | "fontawesome"
                | "fontawesome5"
                | "marginnote"
                | "silence"
                | "faktor"
                | "mathdots"
                | "boldline"
                | "fixme"
                | "endnotes"
                | "textpos"
                | "soulutf8"
                | "subdepth"
                | "cmap"
                | "mciteplus"
                | "aas_macros"
                | "deluxetable"
                | "everypage"
                | "delarray"
                | "mdwlist"
                | "crop"
                | "supertabular"
                | "MnSymbol"
                | "algcompatible"
                | "dirtytalk"
                | "eufrak"
                | "nameref"
                | "marvosym"
                | "eqparbox"
                | "mdwtab"
                | "nccmath"
                | "textgreek"
                | "pict2e"
                | "babelbib"
                | "epic"
                | "time"
                | "bbding"
                | "tikz-3dplot"
                | "mathpartir"
                | "environ"
                | "mathalfa"
                | "bytefield"
                | "savesym"
                | "perpage"
                | "achemso"
                | "mhchem"
                | "eurosym"
                | "ctable"
                | "changes"
                | "lastpage"
                | "type1cm"
                | "subfloat"
                | "xr"
                | "hypcap"
                | "tikz-qtree"
                | "eso-pic"
                | "underscore"
                | "proof"
                | "tensor"
                | "xstring"
                | "datetime"
                | "scrextend"
                | "mdwmath"
                | "titling"
                | "svg"
                | "bigints"
                | "prettyref"
                | "apacite"
                | "numprint"
                | "aliascnt"
                | "minted"
                | "pdfcomment"
                | "a4wide"
                | "quotmark"
                | "quoting"
                | "calrsfs"
                | "ascmac"
                | "eqnarray"
                | "subeqnarray"
                | "bigdelim"
                | "romannum"
                | "yfonts"
                | "hypernat"
                | "qtree"
                | "exscale"
                | "complexity"
                | "varioref"
                | "upquote"
                | "here"
                | "icomma"
                | "tikz-dependency"
                | "eepic"
                | "minibox"
                | "shadow"
        ) || [
            "neurips", "nips", "icml", "iclr", "cvpr", "iccv", "eccv", "wacv", "acl", "emnlp",
            "naacl", "eacl", "coling", "aaai", "ijcai", "aistats",
        ]
        .iter()
        .any(|p| name.starts_with(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_vfs::MemoryVfs;

    #[test]
    fn apply_latex_class_lengths_matches_pdflatex_and_is_idempotent() {
        let vfs = MemoryVfs::new();
        let mut fonts = FontSystem::load_from_vfs(&vfs);
        let mut hyphen = HyphenationDict::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let mut vm = TexVm::new(
            Eqtb::new(),
            &mut interner,
            &mut macros,
            &mut fonts,
            &mut hyphen,
            &vfs,
        );

        for (pt_opt, exp_odd, exp_lmi, exp_fnsep, exp_topsep_w) in [
            (10, 62, 1_638_402, 435_814, 8 * 65_536),
            (11, 54, 1_794_052, 504_627, 9 * 65_536),
            (12, 39, 1_925_100, 550_502, 10 * 65_536),
        ] {
            vm.eqtb.set_count(CountReg::CLASS_PT, pt_opt, true);
            vm.apply_latex_class_lengths();
            let h1 = vm.eqtb.state_hash();
            vm.apply_latex_class_lengths();
            assert_eq!(vm.eqtb.state_hash(), h1, "must be idempotent at {pt_opt}pt");
            assert_eq!(
                vm.eqtb.dimen(DimenReg::LATEX_ODDSIDEMARGIN),
                Scaled::from_pt_int(exp_odd)
            );
            assert_eq!(
                vm.eqtb.dimen(DimenReg::LATEX_LEFTMARGINI),
                Scaled::from_sp(exp_lmi)
            );
            assert_eq!(
                vm.eqtb.dimen(DimenReg::LATEX_FOOTNOTESEP),
                Scaled::from_sp(exp_fnsep)
            );
            assert_eq!(
                vm.eqtb.skip(SkipReg::LATEX_TOPSEP).width,
                Scaled::from_sp(exp_topsep_w)
            );
        }
    }
}
