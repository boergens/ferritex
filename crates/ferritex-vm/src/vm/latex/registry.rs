//! Names of the native LaTeX layer: LaTeX lengths, counters and commands, and the package list.

use crate::vm::*;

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
                ("linewidth", DimenReg::HSIZE),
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
                ("doublerulesep", DimenReg::LATEX_MISC_DIMEN),
                ("extrarowheight", DimenReg::LATEX_MISC_DIMEN),
                ("marginparwidth", DimenReg::LATEX_MISC_DIMEN),
                ("marginparsep", DimenReg::LATEX_MISC_DIMEN),
                ("marginparpush", DimenReg::LATEX_MISC_DIMEN),
                ("unitlength", DimenReg::LATEX_MISC_DIMEN),
                ("bibsep", DimenReg::LATEX_MISC_DIMEN),
                ("labelwidth", DimenReg::LATEX_MISC_DIMEN),
                ("labelsep", DimenReg::LATEX_MISC_DIMEN),
                ("leftmargin", DimenReg::LATEX_MISC_DIMEN),
                ("rightmargin", DimenReg::LATEX_MISC_DIMEN),
                ("listparindent", DimenReg::LATEX_MISC_DIMEN),
                ("itemindent", DimenReg::LATEX_MISC_DIMEN),
                ("algorithmicindent", DimenReg::LATEX_MISC_DIMEN),
                ("heavyrulewidth", DimenReg::LATEX_MISC_DIMEN),
                ("lightrulewidth", DimenReg::LATEX_MISC_DIMEN),
                ("cmidrulewidth", DimenReg::LATEX_MISC_DIMEN),
                ("aboverulesep", DimenReg::LATEX_MISC_DIMEN),
                ("belowrulesep", DimenReg::LATEX_MISC_DIMEN),
                ("abovetopsep", DimenReg::LATEX_MISC_DIMEN),
                ("belowbottomsep", DimenReg::LATEX_MISC_DIMEN),
                ("defaultaddspace", DimenReg::LATEX_MISC_DIMEN),
                ("cmidrulesep", DimenReg::LATEX_MISC_DIMEN),
                ("cmidrulekern", DimenReg::LATEX_MISC_DIMEN),
                ("LTcapwidth", DimenReg::HSIZE),
                ("ULdepth", DimenReg::LATEX_MISC_DIMEN),
                ("ALG@thistlm", DimenReg::LATEX_ZERO_DIMEN),
                ("xymatrixcolsep", DimenReg::LATEX_MISC_DIMEN),
                ("xymatrixrowsep", DimenReg::LATEX_MISC_DIMEN),
                ("bibhang", DimenReg::LATEX_MISC_DIMEN),
                ("bibindent", DimenReg::LATEX_MISC_DIMEN),
                ("headwidth", DimenReg::HSIZE),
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
                ("dblfloatsep", SkipReg::LATEX_FLOATSEP),
                ("dbltextfloatsep", SkipReg::LATEX_TEXTFLOATSEP),
                ("abovecaptionskip", SkipReg::LATEX_ABOVECAPTIONSKIP),
                ("belowcaptionskip", SkipReg::LATEX_BELOWCAPTIONSKIP),
                ("itemsep", SkipReg::LATEX_ITEMSEP),
                ("topsep", SkipReg::LATEX_TOPSEP),
                ("partopsep", SkipReg::LATEX_MISC_SKIP),
                ("parsep", SkipReg::LATEX_MISC_SKIP),
                ("Urlmuskip", SkipReg::LATEX_MISC_SKIP),
            ];
            for (name, reg) in latex_skips {
                let id = self.interner.intern(name);
                self.eqtb.set_cs(id, CsBinding::SkipDef(reg as u16), true);
            }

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
                ("interdisplaylinepenalty", CountReg::LATEX_MISC_COUNT),
                ("secnumdepth", CountReg::LATEX_MISC_COUNT),
                ("tocdepth", CountReg::LATEX_MISC_COUNT),
                ("c@secnumdepth", CountReg::LATEX_MISC_COUNT),
                ("c@tocdepth", CountReg::LATEX_MISC_COUNT),
                ("bottomnumber", CountReg::LATEX_MISC_COUNT),
                ("topnumber", CountReg::LATEX_MISC_COUNT),
                ("totalnumber", CountReg::LATEX_MISC_COUNT),
                ("dbltopnumber", CountReg::LATEX_MISC_COUNT),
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
                ("thesection", 0u8, self.tokenize_tex_snippet("\\arabic{section}", SourceSpan::default())),
                ("thesubsection", 0u8, self.tokenize_tex_snippet("\\arabic{section}.\\arabic{subsection}", SourceSpan::default())),
                ("thefigure", 0u8, self.tokenize_tex_snippet("\\arabic{figure}", SourceSpan::default())),
                ("thetable", 0u8, self.tokenize_tex_snippet("\\arabic{table}", SourceSpan::default())),
                ("thepage", 0u8, self.tokenize_tex_snippet("\\arabic{page}", SourceSpan::default())),
                ("thefootnote", 0u8, self.tokenize_tex_snippet("\\arabic{footnote}", SourceSpan::default())),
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
                        long: true,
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
                ("voidb@x", CsBinding::CharDef(3880)),
                ("strutbox", CsBinding::CharDef(3881)),
                ("@tempboxa", CsBinding::CharDef(3882)),
                ("@tempboxb", CsBinding::CharDef(3883)),
                ("rootbox", CsBinding::CharDef(3884)),
                ("tmpbox", CsBinding::CharDef(3885)),
                ("@let@token", CsBinding::Primitive(PrimId::Relax as u16)),
                ("interfootnotelinepenalty", CsBinding::CountDef(CountReg::LATEX_MISC_COUNT as u16)),
                ("count@", CsBinding::CountDef(3870)),
                ("@tempcnta", CsBinding::CountDef(3871)),
                ("@tempcntb", CsBinding::CountDef(3872)),
                ("@tempcntc", CsBinding::CountDef(3873)),
                ("mscount", CsBinding::CountDef(3874)),
                ("maxdimen", CsBinding::DimenDef(DimenReg::LATEX_MAXDIMEN as u16)),
                ("z@", CsBinding::DimenDef(DimenReg::LATEX_ZERO_DIMEN as u16)),
                ("normallineskiplimit", CsBinding::DimenDef(DimenReg::LATEX_ZERO_DIMEN as u16)),
                ("p@", CsBinding::DimenDef(DimenReg::LATEX_ONE_PT as u16)),
                ("jot", CsBinding::DimenDef(DimenReg::LATEX_JOT as u16)),
                ("arrayrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ARRAYRULEWIDTH as u16)),
                ("colrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ARRAYRULEWIDTH as u16)),
                ("dimen@", CsBinding::DimenDef(3870)),
                ("dimen@i", CsBinding::DimenDef(3871)),
                ("dimen@ii", CsBinding::DimenDef(3872)),
                ("@tempdima", CsBinding::DimenDef(3873)),
                ("@tempdimb", CsBinding::DimenDef(3874)),
                ("@tempdimc", CsBinding::DimenDef(3875)),
                ("epsfxsize", CsBinding::DimenDef(3876)),
                ("epsfysize", CsBinding::DimenDef(3877)),
                ("epsftsize", CsBinding::DimenDef(3878)),
                ("epsfrsize", CsBinding::DimenDef(3879)),
                ("epsfframemargin", CsBinding::DimenDef(3880)),
                ("epsfframethickness", CsBinding::DimenDef(3881)),
                ("FBwidth", CsBinding::DimenDef(DimenReg::HSIZE as u16)),
                ("z@skip", CsBinding::SkipDef(SkipReg::LATEX_ZERO_SKIP as u16)),
                ("smallskipamount", CsBinding::SkipDef(SkipReg::LATEX_SMALLSKIP_AMOUNT as u16)),
                ("medskipamount", CsBinding::SkipDef(SkipReg::LATEX_MEDSKIP_AMOUNT as u16)),
                ("bigskipamount", CsBinding::SkipDef(SkipReg::LATEX_BIGSKIP_AMOUNT as u16)),
                ("normalbaselineskip", CsBinding::SkipDef(SkipReg::BASELINESKIP as u16)),
                ("normallineskip", CsBinding::SkipDef(SkipReg::LINESKIP as u16)),
                ("hideskip", CsBinding::SkipDef(SkipReg::LATEX_MISC_SKIP as u16)),
                ("skip@", CsBinding::SkipDef(3870)),
                ("@tempskipa", CsBinding::SkipDef(3871)),
                ("@tempskipb", CsBinding::SkipDef(3872)),
                ("@tempskipc", CsBinding::SkipDef(3873)),
                ("muskip@", CsBinding::MuskipDef(3870)),
                ("toks@", CsBinding::ToksDef(3870)),
                ("@temptokena", CsBinding::ToksDef(3871)),
                ("@temptokenb", CsBinding::ToksDef(3872)),
                ("headline", CsBinding::ToksDef(3873)),
                ("footline", CsBinding::ToksDef(3874)),
                ("aclfinaltrue", CsBinding::Primitive(PrimId::Relax as u16)),
                ("icbfinalcopy", CsBinding::Primitive(PrimId::Relax as u16)),
                ("draftfalse", CsBinding::Primitive(PrimId::Relax as u16)),
                ("mathalpha", CsBinding::CharDef(7)),
                ("reset@font", CsBinding::Primitive(PrimId::SwitchRm as u16)),
                ("fnmsep", CsBinding::LetChar(',', CatCode::Other)),
                ("headrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ARRAYRULEWIDTH as u16)),
                ("footrulewidth", CsBinding::DimenDef(DimenReg::LATEX_ZERO_DIMEN as u16)),
                ("pgfplotbarwidth", CsBinding::DimenDef(DimenReg::LATEX_JOT as u16)),
                ("ifbtasfinal", CsBinding::Primitive(PrimId::IfTrue as u16)),
            ] {
                let id = self.interner.intern(bname);
                if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                    self.eqtb.set_cs(id, bval, true);
                }
            }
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
