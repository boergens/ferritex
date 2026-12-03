//! Paper-local `.sty`/`.cls` file execution and rich `\title`/`\author`/`\date` evaluation.

use crate::vm::*;

const MAX_LOCAL_STY_BYTES: usize = 64 * 1024;
const MAX_LOCAL_CLS_BYTES: usize = 24 * 1024;
const MAX_LOCAL_PKG_DEPTH: usize = 16;
const MAX_LOCAL_PKGS_PER_JOB: usize = 64;

/// Core structural commands owned by the native layout engine that a local `.sty`/`.cls`
/// must not clobber into unimplemented raw-LaTeX2e output-routine internals.
const PROTECTED_STRUCTURAL_CMDS: &[&str] = &[
    "begin",
    "end",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "caption",
    "label",
    "ref",
    "eqref",
    "pageref",
    "cite",
    "shortcite",
    "citeauthor",
    "citeyear",
    "citep",
    "citet",
    "citealt",
    "citealp",
    "bibliography",
    "bibliographystyle",
    "thebibliography",
    "endthebibliography",
    "figure",
    "endfigure",
    "table",
    "endtable",
    "itemize",
    "enditemize",
    "enumerate",
    "endenumerate",
    "description",
    "enddescription",
    "includegraphics",
    "footnote",
    "thanks",
    "sthanks",
    "abstract",
    "endabstract",
    "normalsize",
    "small",
    "footnotesize",
    "scriptsize",
    "tiny",
    "large",
    "Large",
    "LARGE",
    "huge",
    "Huge",
    "rm",
    "sf",
    "tt",
    "bf",
    "it",
    "sl",
    "sc",
    "rmfamily",
    "sffamily",
    "ttfamily",
    "bfseries",
    "itshape",
    "slshape",
    "scshape",
    "upshape",
    "mdseries",
    "normalfont",
    "emph",
    "textbf",
    "textit",
    "texttt",
    "textrm",
    "textsc",
    "textsf",
    "textup",
    "textmd",
    "textnormal",
    "twocolumn",
    "onecolumn",
    "newpage",
    "clearpage",
    "cleardoublepage",
    "pagestyle",
    "thispagestyle",
    "frontmatter",
    "endfrontmatter",
];

/// Title-block commands restored together whenever a local `.sty`/`.cls` tries to replace
/// `\maketitle` with raw LaTeX2e page/insert internals (`\@topnum`, `\newpage`, etc.).
const PROTECTED_TITLE_CMDS: &[&str] = &[
    "maketitle",
    "title",
    "author",
    "date",
    "name",
    "address",
    "twoauthors",
    "threeauthors",
    "fourauthors",
];

impl<'a> TexVm<'a> {
    // =========================================================================
    // Internal Eqtb key-value & token-list helpers (zero extra fields on TexVm,
    // automatically preserved across Copy-on-Write checkpoints)
    // =========================================================================

    pub(in crate::vm) fn get_internal_toks(&mut self, key: &str) -> Option<Vec<Token>> {
        let id = self.interner.lookup(key)?;
        match self.eqtb.cs(id) {
            CsBinding::Macro(mid) => Some(self.macros.get(mid).body.clone()),
            _ => None,
        }
    }

    pub(in crate::vm) fn set_internal_toks(&mut self, key: &str, body: Vec<Token>) {
        let id = self.interner.intern(key);
        let mid = self.macros.alloc(MacroDef {
            name: id,
            param_count: 0,
            prefix_tokens: Vec::new(),
            param_delimiters: Vec::new(),
            optional_default: None,
            long: true,
            outer: false,
            protected: false,
            body,
        });
        self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
    }

    pub(in crate::vm) fn append_internal_toks(&mut self, key: &str, extra: &[Token]) {
        let mut cur = self.get_internal_toks(key).unwrap_or_default();
        cur.extend_from_slice(extra);
        self.set_internal_toks(key, cur);
    }

    pub(in crate::vm) fn get_internal_str(&mut self, key: &str) -> Option<String> {
        let toks = self.get_internal_toks(key)?;
        let mut s = String::with_capacity(toks.len());
        for t in toks {
            if let TokenKind::Char { ch, .. } = t.kind {
                s.push(ch);
            }
        }
        Some(s)
    }

    pub(in crate::vm) fn set_internal_str(&mut self, key: &str, val: &str, span: SourceSpan) {
        let toks = Self::str_to_other_tokens(val, span);
        self.set_internal_toks(key, toks);
    }

    fn append_csv_internal_str(&mut self, key: &str, opts: &str, span: SourceSpan) {
        let trimmed = opts.trim();
        if trimmed.is_empty() {
            return;
        }
        let next = match self.get_internal_str(key) {
            Some(existing) if !existing.trim().is_empty() => format!("{existing},{trimmed}"),
            _ => trimmed.to_string(),
        };
        self.set_internal_str(key, &next, span);
    }

    // =========================================================================
    // Goal 1: Paper-local `.sty` and `.cls` execution & option/header macros
    // =========================================================================

    pub(in crate::vm) fn record_document_class_options(&mut self, opt_str: &str, span: SourceSpan) {
        self.set_internal_str("__ftx_class_opts", opt_str.trim(), span);
    }

    fn active_pkg_stack_entries(&mut self) -> Vec<(String, u8)> {
        let Some(raw) = self.get_internal_str("__ftx_pkg_stack") else {
            return Vec::new();
        };
        raw.lines()
            .filter_map(|line| {
                let (id, cat_s) = line.split_once('\t')?;
                let cat = cat_s.parse::<u8>().ok()?;
                Some((id.to_string(), cat))
            })
            .collect()
    }

    fn save_active_pkg_stack_entries(&mut self, entries: &[(String, u8)], span: SourceSpan) {
        let mut s = String::new();
        for (i, (id, cat)) in entries.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.push_str(id);
            s.push('\t');
            s.push_str(&cat.to_string());
        }
        self.set_internal_str("__ftx_pkg_stack", &s, span);
    }

    pub(in crate::vm) fn in_local_pkg_or_cls(&mut self) -> bool {
        !self.active_pkg_stack_entries().is_empty()
    }

    fn current_active_pkg_id(&mut self) -> Option<String> {
        self.active_pkg_stack_entries().pop().map(|(id, _)| id)
    }

    fn seed_package_kernel_defaults(&mut self, span: SourceSpan) {
        // Ensure `\@empty` is non-`\long` (`\def\@empty{}` in `latex.ltx`), so `\def\@tempa{#1}\ifx\@tempa\@empty`
        // and `fancyhdr.sty`'s `\def\temp@ty{#2}\ifx\@empty\temp@ty` compare equal on empty arguments.
        let empty_cs = self.interner.intern("@empty");
        let empty_mid = self.macros.alloc(MacroDef {
            name: empty_cs,
            param_count: 0,
            prefix_tokens: Vec::new(),
            param_delimiters: Vec::new(),
            optional_default: None,
            long: false,
            outer: false,
            protected: false,
            body: Vec::new(),
        });
        self.eqtb.set_cs(empty_cs, CsBinding::Macro(empty_mid), true);

        for (alias_name, prim) in [
            ("@xp", PrimId::Expandafter),
            ("@nx", PrimId::Noexpand),
        ] {
            let id = self.interner.intern(alias_name);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                self.eqtb
                    .set_cs(id, CsBinding::Primitive(prim as u16), true);
            }
        }

        for empty_name in [
            "@thanks",
            "@thefnmark",
            "@mpfn",
            "@author",
            "@title",
            "@date",
            "CurrentOption",
            "@currname",
            "@currext",
            "@currnamestack",
            "ps@empty",
            "ps@plain",
            "ps@headings",
            "ps@myheadings",
            "@currsize",
            "sf@size",
            "tf@size",
            "ssf@size",
            "@citestyle",
            "end@float",
            "end@dblfloat",
            "@tempa",
            "@tempb",
            "@tempc",
        ] {
            let id = self.interner.intern(empty_name);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                let mid = self.macros.alloc(MacroDef {
                    name: id,
                    param_count: 0,
                    prefix_tokens: Vec::new(),
                    param_delimiters: Vec::new(),
                    optional_default: None,
                    long: false,
                    outer: false,
                    protected: false,
                    body: Vec::new(),
                });
                self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
            }
        }
        for (sz_macro, sz_val) in [
            ("vipt", "6"),
            ("viipt", "7"),
            ("viiipt", "8"),
            ("ixpt", "9"),
            ("xpt", "10"),
            ("xipt", "10.95"),
            ("xiipt", "12"),
            ("xivpt", "14.4"),
            ("xviipt", "17.28"),
            ("xxpt", "20.74"),
            ("xxvpt", "24.88"),
            ("@vipt", "6"),
            ("@viipt", "7"),
            ("@viiipt", "8"),
            ("@ixpt", "9"),
            ("@xpt", "10"),
            ("@xipt", "10.95"),
            ("@xiipt", "12"),
            ("@xivpt", "14.4"),
            ("@xviipt", "17.28"),
            ("@xxpt", "20.74"),
            ("@xxvpt", "24.88"),
            ("@thmcountersep", "."),
            ("@thmcounterend", "."),
            ("thm@headpunct", "."),
            ("ver@amsmath.sty", "2024/06/01 v2.17"),
            ("ver@amssymb.sty", "2024/06/01 v3.02"),
            ("ver@amsthm.sty", "2024/06/01 v2.20"),
            ("ver@graphicx.sty", "2024/06/01 v1.2"),
            ("ver@hyperref.sty", "2024/06/01 v7.01"),
            ("ver@xcolor.sty", "2024/06/01 v2.14"),
            ("ver@color.sty", "2024/06/01 v1.3"),
            ("ver@tikz.sty", "2024/06/01 v3.1"),
        ] {
            let id = self.interner.intern(sz_macro);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                let mid = self.macros.alloc(MacroDef {
                    name: id,
                    param_count: 0,
                    prefix_tokens: Vec::new(),
                    param_delimiters: Vec::new(),
                    optional_default: None,
                    long: false,
                    outer: false,
                    protected: false,
                    body: Self::str_to_other_tokens(sz_val, span),
                });
                self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
            }
        }
        // `\@thmcounter#1` (`ltthm.dtx`): `\noexpand\arabic{#1}` -> `\arabic{#1}`
        let thmc_id = self.interner.intern("@thmcounter");
        if matches!(self.eqtb.cs(thmc_id), CsBinding::Undefined) {
            let arab_id = self.interner.intern("arabic");
            let mid = self.macros.alloc(MacroDef {
                name: thmc_id,
                param_count: 1,
                prefix_tokens: Vec::new(),
                param_delimiters: vec![Vec::new()],
                optional_default: None,
                long: false,
                outer: false,
                protected: false,
                body: vec![
                    Token::new(TokenKind::ControlSeq(arab_id), span),
                    Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ),
                    Token::new(TokenKind::ParamSlot(1), span),
                    Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ),
                ],
            });
            self.eqtb.set_cs(thmc_id, CsBinding::Macro(mid), true);
        }
        for (font_hook, target_cs) in [("thm@headfont", "bfseries"), ("thm@bodyfont", "itshape")] {
            let id = self.interner.intern(font_hook);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                let tgt = self.interner.intern(target_cs);
                let mid = self.macros.alloc(MacroDef {
                    name: id,
                    param_count: 0,
                    prefix_tokens: Vec::new(),
                    param_delimiters: Vec::new(),
                    optional_default: None,
                    long: false,
                    outer: false,
                    protected: false,
                    body: vec![Token::new(TokenKind::ControlSeq(tgt), span)],
                });
                self.eqtb.set_cs(id, CsBinding::Macro(mid), true);
            }
        }
        for (ins_name, ins_num) in [("@mpfootins", 252u16), ("footins", 254u16)] {
            let id = self.interner.intern(ins_name);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                self.eqtb.set_cs(id, CsBinding::CharDef(ins_num), true);
            }
        }
        for dim_name in [
            "leftmargini",
            "leftmarginii",
            "leftmarginiii",
            "leftmarginiv",
            "leftmarginv",
            "leftmarginvi",
            "footnotesep",
            "tabbingsep",
            "footheight",
            "affilsep",
            "p@",
            "@tempdima",
            "@tempdimb",
            "@tempdimc",
        ] {
            let id = self.interner.intern(dim_name);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                self.eqtb
                    .set_cs(id, CsBinding::DimenDef(DimenReg::LATEX_MISC_DIMEN as u16), true);
            }
        }
        for skp_name in [
            "@fptop",
            "@fpsep",
            "@fpbot",
            "@dblfptop",
            "@dblfpsep",
            "@dblfpbot",
            "@tempskipa",
            "@tempskipb",
            "thm@preskip",
            "thm@postskip",
            "abovedisplayskip",
            "belowdisplayskip",
            "abovedisplayshortskip",
            "belowdisplayshortskip",
        ] {
            let id = self.interner.intern(skp_name);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                self.eqtb
                    .set_cs(id, CsBinding::SkipDef(SkipReg::LATEX_MISC_SKIP as u16), true);
            }
        }
        for (creg_name, creg_slot) in [
            ("c@page", CountReg::PAGE_NO),
            ("c@section", CountReg::SECTION_NO),
            ("c@subsection", CountReg::SUBSECTION_NO),
            ("c@subsubsection", CountReg::SUBSUBSECTION_NO),
            ("c@figure", CountReg::FIGURE_NO),
            ("c@table", CountReg::TABLE_NO),
            ("c@equation", CountReg::EQUATION_NO),
            ("c@footnote", CountReg::FOOTNOTE_NO),
        ] {
            let id = self.interner.intern(creg_name);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                self.eqtb
                    .set_cs(id, CsBinding::CountDef(creg_slot as u16), true);
            }
        }
        for cnt_name in [
            "@topnum",
            "@botnum",
            "@dbltopnum",
            "c@mpfootnote",
            "c@enumi",
            "c@enumii",
            "c@enumiii",
            "c@enumiv",
            "@lowpenalty",
            "@medpenalty",
            "@highpenalty",
            "@beginparpenalty",
            "@endparpenalty",
            "@itempenalty",
            "@secpenalty",
            "@auxout",
            "@partaux",
            "@mainaux",
            "@tempcnta",
            "@tempcntb",
            "@psc",
        ] {
            let id = self.interner.intern(cnt_name);
            if matches!(self.eqtb.cs(id), CsBinding::Undefined) {
                self.eqtb
                    .set_cs(id, CsBinding::CountDef(CountReg::LATEX_MISC_COUNT as u16), true);
            }
        }
        let let_id = self.interner.intern("let");
        let iftrue_id = self.interner.intern("iftrue");
        let iffalse_id = self.interner.intern("iffalse");
        let class_opts_twocol = self
            .get_internal_str("__ftx_class_opts")
            .is_some_and(|s| s.split(',').any(|o| o.trim() == "twocolumn"));
        let cw = self.eqtb.dimen(DimenReg::COLUMNWIDTH).sp();
        let ftw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH).sp();
        let is_twocol = (cw > 0 && ftw > cw) || class_opts_twocol;
        for stem in [
            "@twoside",
            "@twocolumn",
            "@mparswitch",
            "@compatibility",
            "@filesw",
            "@tempswa",
            "@restonecol",
            "@titlepage",
            "@openright",
            "@mainmatter",
            "@reversemargin",
            "@afterindent",
            "@nobreak",
            "@minipage",
            "@specialpage",
            "@firstcolumn",
        ] {
            let if_id = self.interner.intern(&format!("if{stem}"));
            if stem == "@twocolumn" {
                let p = if is_twocol {
                    PrimId::IfTrue
                } else {
                    PrimId::IfFalse
                };
                self.eqtb
                    .set_cs(if_id, CsBinding::Primitive(p as u16), true);
            } else if matches!(self.eqtb.cs(if_id), CsBinding::Undefined) {
                self.eqtb
                    .set_cs(if_id, CsBinding::Primitive(PrimId::IfFalse as u16), true);
            }
            let true_id = self.interner.intern(&format!("{stem}true"));
            if matches!(self.eqtb.cs(true_id), CsBinding::Undefined) {
                let mid = self.macros.alloc(MacroDef {
                    name: true_id,
                    param_count: 0,
                    prefix_tokens: Vec::new(),
                    param_delimiters: Vec::new(),
                    optional_default: None,
                    long: false,
                    outer: false,
                    protected: false,
                    body: vec![
                        Token::new(TokenKind::ControlSeq(let_id), span),
                        Token::new(TokenKind::ControlSeq(if_id), span),
                        Token::new(TokenKind::ControlSeq(iftrue_id), span),
                    ],
                });
                self.eqtb.set_cs(true_id, CsBinding::Macro(mid), true);
            }
            let false_id = self.interner.intern(&format!("{stem}false"));
            if matches!(self.eqtb.cs(false_id), CsBinding::Undefined) {
                let mid = self.macros.alloc(MacroDef {
                    name: false_id,
                    param_count: 0,
                    prefix_tokens: Vec::new(),
                    param_delimiters: Vec::new(),
                    optional_default: None,
                    long: false,
                    outer: false,
                    protected: false,
                    body: vec![
                        Token::new(TokenKind::ControlSeq(let_id), span),
                        Token::new(TokenKind::ControlSeq(if_id), span),
                        Token::new(TokenKind::ControlSeq(iffalse_id), span),
                    ],
                });
                self.eqtb.set_cs(false_id, CsBinding::Macro(mid), true);
            }
        }
    }

    fn snapshot_native_bindings_before_pkg(&mut self, pkg_id: &str, span: SourceSpan) {
        let mut saved = String::new();
        for &name in PROTECTED_STRUCTURAL_CMDS.iter().chain(PROTECTED_TITLE_CMDS.iter()) {
            if let Some(cid) = self.interner.lookup(name) {
                if let CsBinding::Primitive(v) = self.eqtb.cs(cid) {
                    if !saved.is_empty() {
                        saved.push(',');
                    }
                    saved.push_str(name);
                    saved.push('=');
                    saved.push_str(&v.to_string());
                }
            }
        }
        self.set_internal_str(&format!("__ftx_saved_prims_{pkg_id}"), &saved, span);
    }

    fn restore_native_bindings_after_pkg(&mut self, pkg_id: &str) {
        let Some(saved) = self.get_internal_str(&format!("__ftx_saved_prims_{pkg_id}")) else {
            return;
        };
        let maketitle_clobbered = self
            .interner
            .lookup("maketitle")
            .map_or(false, |cid| !matches!(self.eqtb.cs(cid), CsBinding::Primitive(_)));

        for pair in saved.split(',').filter(|s| !s.is_empty()) {
            let Some((name, val_s)) = pair.split_once('=') else {
                continue;
            };
            let Ok(v) = val_s.parse::<u16>() else {
                continue;
            };
            let is_structural = PROTECTED_STRUCTURAL_CMDS.contains(&name);
            let is_title = PROTECTED_TITLE_CMDS.contains(&name);
            if is_structural || (is_title && maketitle_clobbered) {
                let cid = self.interner.intern(name);
                self.eqtb.set_cs(cid, CsBinding::Primitive(v), true);
            }
        }

        // If the local `.sty`/`.cls` switched `\rmdefault` to Times (`ptm`/`newtxtext`/`txr`),
        // activate Times virtual fonts cleanly.
        if let Some(rm_id) = self.interner.lookup("rmdefault") {
            if let CsBinding::Macro(mid) = self.eqtb.cs(rm_id) {
                let rm = self.tokens_to_plain_text(&self.macros.get(mid).body.clone());
                if matches!(rm.trim(), "ptm" | "newtxtext" | "txr" | "ptmr") {
                    self.fonts.activate_times_virtual_fonts(self.vfs);
                }
            }
        }
    }

    fn consume_optional_release_date_bracket(&mut self) {
        if self.in_document {
            return;
        }
        while let Some(tok) = self.next_raw_token() {
            if matches!(
                tok.kind,
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                }
            ) {
                continue;
            }
            if matches!(tok.kind, TokenKind::Char { ch: '[', .. }) {
                let mut inner = Vec::new();
                let mut closed = false;
                while let Some(t2) = self.next_raw_token() {
                    if matches!(t2.kind, TokenKind::Char { ch: ']', .. }) {
                        closed = true;
                        break;
                    }
                    inner.push(t2);
                }
                if closed {
                    let s = self.tokens_to_plain_text(&inner);
                    let st = s.trim();
                    if st.is_empty() || st.as_bytes()[0].is_ascii_digit() {
                        return;
                    }
                    let mut restore = vec![tok];
                    restore.extend(inner);
                    restore.push(Token::new(
                        TokenKind::Char {
                            ch: ']',
                            cat: CatCode::Other,
                        },
                        tok.span,
                    ));
                    self.push_tokens(restore);
                    return;
                }
            }
            self.back_input(tok);
            return;
        }
    }

    fn mount_local_pkg_or_cls(
        &mut self,
        ext: &str,
        raw_name: &str,
        explicit_opts: Option<&str>,
        remaining_pkgs: &[&str],
        span: SourceSpan,
    ) -> bool {
        let stem = raw_name
            .trim()
            .trim_end_matches(&format!(".{ext}"))
            .trim();
        if stem.is_empty() {
            return false;
        }
        let ver_key = format!("ver@{stem}.{ext}");
        let pkg_id = format!("{ext}:{stem}");
        let opt_key = format!("__ftx_opt_{pkg_id}");
        if let Some(opts) = explicit_opts {
            self.append_csv_internal_str(&opt_key, opts, span);
        }

        // Duplicate / cycle guard: in LaTeX2e, a loaded package/class defines `\ver@<name>.<ext>`.
        if let Some(vid) = self.interner.lookup(&ver_key) {
            if !matches!(self.eqtb.cs(vid), CsBinding::Undefined) {
                return true;
            }
        }

        let filename = format!("{stem}.{ext}");
        let Some((resolved_path, bytes)) = self.lookup_local_only_bytes(&filename) else {
            return false;
        };

        let max_bytes = if ext == "cls" {
            MAX_LOCAL_CLS_BYTES
        } else {
            MAX_LOCAL_STY_BYTES
        };
        if bytes.len() > max_bytes {
            return false;
        }

        let mut stack = self.active_pkg_stack_entries();
        if stack.len() >= MAX_LOCAL_PKG_DEPTH {
            self.report(
                Severity::Warning,
                span,
                format!("Local package nesting limit reached at `{resolved_path}'; skipped"),
            );
            return true;
        }

        let loaded_cnt = self
            .get_internal_str("__ftx_local_pkg_count")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        if loaded_cnt >= MAX_LOCAL_PKGS_PER_JOB {
            return true;
        }
        self.set_internal_str(
            "__ftx_local_pkg_count",
            &(loaded_cnt + 1).to_string(),
            span,
        );

        // Mark loaded BEFORE pushing so direct or indirect self-cycles terminate cleanly.
        self.set_internal_str(&ver_key, "2024/06/01 v1.0", span);
        self.seed_package_kernel_defaults(span);
        self.snapshot_native_bindings_before_pkg(&pkg_id, span);

        // If `\usepackage[opts]{pkg1,pkg2,pkg3}` still has remaining packages after `pkg1`,
        // queue `\RequirePackage[opts]{pkg2,pkg3}` BELOW `pkg1` on the LIFO input stack so
        // `pkg1` runs completely (and restores `@` catcode) before `pkg2` starts.
        if !remaining_pkgs.is_empty() {
            let rem_joined = remaining_pkgs.join(",");
            let snip = match explicit_opts.map(str::trim).filter(|s| !s.is_empty()) {
                Some(o) => format!("\\RequirePackage[{o}]{{{rem_joined}}}"),
                None => format!("\\RequirePackage{{{rem_joined}}}"),
            };
            let rem_toks = self.tokenize_tex_snippet(&snip, span);
            self.push_tokens(rem_toks);
        }

        // Push end-of-package hook token underneath the file frame (runs on normal EOF AND `\endinput`).
        let end_cs = self.interner.intern("__ferritex_end_local_file");
        self.push_tokens(vec![Token::new(TokenKind::ControlSeq(end_cs), span)]);

        // Save current `@` catcode and switch `@` to Letter while reading the `.sty`/`.cls`.
        let old_at = self.eqtb.catcode('@') as u8;
        stack.push((pkg_id, old_at));
        self.save_active_pkg_stack_entries(&stack, span);
        self.eqtb.set_catcode('@', CatCode::Letter, false);

        let fid = self.register_input_file(&resolved_path);
        self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
        true
    }

    pub(in crate::vm) fn try_load_local_package(
        &mut self,
        pkg_name: &str,
        opts: Option<&[Token]>,
        remaining_pkgs: &[&str],
        span: SourceSpan,
    ) -> bool {
        let trimmed = pkg_name.trim();
        if trimmed == "authblk" {
            self.set_internal_str("__ftx_multi_author_pkg", "1", span);
        }
        self.consume_optional_release_date_bracket();
        // Skip bundled copies of engine-level CTAN packages that rely on deep pdfTeX/PGF internals.
        if matches!(
            trimmed,
            "gnuplot-lua-tikz" | "pax" | "autonum" | "tabu" | "audioicons"
        ) {
            return false;
        }
        let opt_s = opts.map(|t| self.tokens_to_plain_text(t));
        self.mount_local_pkg_or_cls("sty", pkg_name, opt_s.as_deref(), remaining_pkgs, span)
    }

    pub(in crate::vm) fn try_load_local_class(&mut self, class_name: &str, span: SourceSpan) -> bool {
        self.consume_optional_release_date_bracket();
        let cls_opts = self.get_internal_str("__ftx_class_opts");
        self.mount_local_pkg_or_cls("cls", class_name, cls_opts.as_deref(), &[], span)
    }

    pub(in crate::vm) fn mark_multi_author_package(&mut self, pkg_name: &str, span: SourceSpan) {
        if matches!(pkg_name, "authblk" | "amsaddr") {
            self.set_internal_str("__ftx_multi_author_pkg", "1", span);
        }
    }

    /// `dispatch_primitive` for `PrimId::LocalPkgCmd`.
    pub(in crate::vm) fn handle_local_pkg_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id);
        match name {
            "__ferritex_end_local_file" => {
                let mut stack = self.active_pkg_stack_entries();
                if let Some((pkg_id, old_at)) = stack.pop() {
                    self.save_active_pkg_stack_entries(&stack, span);
                    self.restore_native_bindings_after_pkg(&pkg_id);
                    let atend_key = format!("__ftx_atend_{pkg_id}");
                    let atend_toks = self.get_internal_toks(&atend_key).unwrap_or_default();
                    if !atend_toks.is_empty() {
                        self.set_internal_toks(&atend_key, Vec::new());
                        let prev_r = self.get_internal_str("__ftx_at_restore").unwrap_or_default();
                        let next_r = if prev_r.is_empty() {
                            old_at.to_string()
                        } else {
                            format!("{prev_r},{old_at}")
                        };
                        self.set_internal_str("__ftx_at_restore", &next_r, span);
                        let restore_cs = self.interner.intern("__ferritex_restore_at");
                        self.push_tokens(vec![Token::new(TokenKind::ControlSeq(restore_cs), span)]);
                        self.push_tokens(atend_toks);
                    } else if let Some(cat) = CatCode::from_u8(old_at) {
                        self.eqtb.set_catcode('@', cat, false);
                    }
                }
                None
            }
            "__ferritex_restore_at" => {
                if let Some(raw) = self.get_internal_str("__ftx_at_restore") {
                    let (rest, last_s) = match raw.rsplit_once(',') {
                        Some((r, l)) => (r, l),
                        None => ("", raw.as_str()),
                    };
                    if let Ok(code) = last_s.trim().parse::<u8>() {
                        if let Some(cat) = CatCode::from_u8(code) {
                            self.eqtb.set_catcode('@', cat, false);
                        }
                    }
                    self.set_internal_str("__ftx_at_restore", rest, span);
                }
                None
            }
            "__ferritex_affil_row" => {
                if self.in_maketitle_eval() {
                    return Some(StomachCommand::Char {
                        ch: '\u{1E}',
                        font: self.eqtb.font(),
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    });
                }
                None
            }
            "__ferritex_and_col" => {
                if self.in_maketitle_eval() {
                    return Some(StomachCommand::Char {
                        ch: '\u{1F}',
                        font: self.eqtb.font(),
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    });
                }
                None
            }
            "NeedsTeXFormat" | "ProvidesPackage" | "ProvidesClass" | "ProvidesFile" => {
                let pkg_or_fmt = self.read_braced_or_word_text();
                let ver_opt = self.try_read_bracket_tokens();
                if matches!(name, "ProvidesPackage" | "ProvidesClass") {
                    let ext = if name == "ProvidesPackage" { "sty" } else { "cls" };
                    let stem = pkg_or_fmt.trim();
                    if !stem.is_empty() {
                        let ver_s = ver_opt
                            .map(|t| self.tokens_to_plain_text(&t))
                            .unwrap_or_else(|| String::from("local"));
                        self.set_internal_str(&format!("ver@{stem}.{ext}"), ver_s.trim(), span);
                    }
                }
                None
            }
            "DeclareOption" | "DeclareOptionX" => {
                let is_star = self.consume_optional_star();
                if name == "DeclareOptionX" {
                    let _ = self.try_read_bracket_tokens();
                }
                if is_star {
                    let code = self.read_macro_arg();
                    if let Some(pkg_id) = self.current_active_pkg_id() {
                        self.set_internal_toks(&format!("__ftx_declopt_star_{pkg_id}"), code);
                    }
                } else {
                    let opt_name = self.read_braced_or_word_text();
                    if name == "DeclareOptionX" {
                        let _ = self.try_read_bracket_tokens();
                    }
                    if opt_name.trim() == "*" {
                        let code = self.read_macro_arg();
                        if let Some(pkg_id) = self.current_active_pkg_id() {
                            self.set_internal_toks(&format!("__ftx_declopt_star_{pkg_id}"), code);
                        }
                        return None;
                    }
                    let code = self.read_macro_arg();
                    let clean = opt_name.trim();
                    if !clean.is_empty() {
                        if let Some(pkg_id) = self.current_active_pkg_id() {
                            self.set_internal_toks(
                                &format!("__ftx_declopt_{pkg_id}_{clean}"),
                                code,
                            );
                            let list_key = format!("__ftx_declopt_list_{pkg_id}");
                            let existing = self.get_internal_str(&list_key).unwrap_or_default();
                            let already = existing.split(',').any(|x| x.trim() == clean);
                            if !already {
                                self.append_csv_internal_str(&list_key, clean, span);
                            }
                        }
                    }
                }
                None
            }
            "ExecuteOptions" | "ExecuteOptionsX" => {
                if name == "ExecuteOptionsX" {
                    let _ = self.try_read_bracket_tokens();
                }
                let opt_list = self.read_braced_or_word_text();
                if let Some(pkg_id) = self.current_active_pkg_id() {
                    let mut out = Vec::new();
                    for opt in opt_list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        if let Some(toks) =
                            self.get_internal_toks(&format!("__ftx_declopt_{pkg_id}_{opt}"))
                        {
                            out.extend(toks);
                        }
                    }
                    self.push_tokens(out);
                }
                None
            }
            "ProcessOptions" | "ProcessOptionsX" => {
                let starred = self.consume_optional_star();
                if name == "ProcessOptionsX" {
                    let _ = self.try_read_bracket_tokens();
                }
                if let Some(pkg_id) = self.current_active_pkg_id() {
                    let class_opts_s = self.get_internal_str("__ftx_class_opts").unwrap_or_default();
                    let explicit_s = self
                        .get_internal_str(&format!("__ftx_opt_{pkg_id}"))
                        .unwrap_or_default();
                    let decl_s = self
                        .get_internal_str(&format!("__ftx_declopt_list_{pkg_id}"))
                        .unwrap_or_default();

                    let parse_opts = |s: &str| -> Vec<String> {
                        s.split(',')
                            .map(str::trim)
                            .filter(|x| !x.is_empty())
                            .map(String::from)
                            .collect()
                    };
                    let class_opts = parse_opts(&class_opts_s);
                    let explicit_opts = parse_opts(&explicit_s);
                    let declared_opts = parse_opts(&decl_s);
                    let star_handler =
                        self.get_internal_toks(&format!("__ftx_declopt_star_{pkg_id}"));

                    let mut queued: Vec<Token> = Vec::new();
                    let push_cur_opt_and_star =
                        |vm: &mut Self, opt: &str, star_body: &[Token], out: &mut Vec<Token>| {
                            let def_snip = format!("\\def\\CurrentOption{{{opt}}}");
                            out.extend(vm.tokenize_tex_snippet(&def_snip, span));
                            out.extend_from_slice(star_body);
                        };

                    if !starred {
                        // Standard `\ProcessOptions`: execute declared options in declaration order,
                        // then run `\DeclareOption*` for unknown explicit options.
                        for d in &declared_opts {
                            let requested = class_opts.iter().any(|c| c == d)
                                || explicit_opts.iter().any(|e| e == d);
                            if requested {
                                if let Some(toks) =
                                    self.get_internal_toks(&format!("__ftx_declopt_{pkg_id}_{d}"))
                                {
                                    queued.extend(toks);
                                }
                            }
                        }
                        if let Some(ref star_body) = star_handler {
                            for e in &explicit_opts {
                                if !declared_opts.iter().any(|d| d == e) {
                                    push_cur_opt_and_star(self, e, star_body, &mut queued);
                                }
                            }
                        }
                    } else {
                        // `\ProcessOptions*`: global class options that match declared options,
                        // followed by explicit options in caller order.
                        for c in &class_opts {
                            if declared_opts.iter().any(|d| d == c)
                                && !explicit_opts.iter().any(|e| e == c)
                            {
                                if let Some(toks) =
                                    self.get_internal_toks(&format!("__ftx_declopt_{pkg_id}_{c}"))
                                {
                                    queued.extend(toks);
                                }
                            }
                        }
                        for e in &explicit_opts {
                            if declared_opts.iter().any(|d| d == e) {
                                if let Some(toks) =
                                    self.get_internal_toks(&format!("__ftx_declopt_{pkg_id}_{e}"))
                                {
                                    queued.extend(toks);
                                }
                            } else if let Some(ref star_body) = star_handler {
                                push_cur_opt_and_star(self, e, star_body, &mut queued);
                            }
                        }
                    }
                    self.push_tokens(queued);
                }
                None
            }
            "PassOptionsToPackage" | "PassOptionsToClass" => {
                let opts = self.read_braced_or_word_text();
                let targets = self.read_braced_or_word_text();
                let ext = if name == "PassOptionsToPackage" {
                    "sty"
                } else {
                    "cls"
                };
                for t in targets.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    self.append_csv_internal_str(&format!("__ftx_opt_{ext}:{t}"), &opts, span);
                }
                None
            }
            "AtEndOfPackage" | "AtEndOfClass" => {
                let toks = self.read_macro_arg();
                if let Some(pkg_id) = self.current_active_pkg_id() {
                    self.append_internal_toks(&format!("__ftx_atend_{pkg_id}"), &toks);
                } else {
                    self.push_tokens(toks);
                }
                None
            }
            "RequirePackageWithOptions" => {
                let pkgs = self.read_braced_or_word_text();
                self.consume_optional_release_date_bracket();
                let cur_opts = self
                    .current_active_pkg_id()
                    .and_then(|id| self.get_internal_str(&format!("__ftx_opt_{id}")))
                    .unwrap_or_default();
                let snip = if cur_opts.trim().is_empty() {
                    format!("\\RequirePackage{{{pkgs}}}")
                } else {
                    format!("\\RequirePackage[{cur_opts}]{{{pkgs}}}")
                };
                let toks = self.tokenize_tex_snippet(&snip, span);
                self.push_tokens(toks);
                None
            }
            "DeclareVoidOption" => {
                let opt_name = self.read_braced_or_word_text();
                let code = self.read_macro_arg();
                let clean = opt_name.trim();
                if !clean.is_empty() {
                    if let Some(pkg_id) = self.current_active_pkg_id() {
                        self.set_internal_toks(&format!("__ftx_declopt_{pkg_id}_{clean}"), code);
                        let list_key = format!("__ftx_declopt_list_{pkg_id}");
                        let existing = self.get_internal_str(&list_key).unwrap_or_default();
                        if !existing.split(',').any(|x| x.trim() == clean) {
                            self.append_csv_internal_str(&list_key, clean, span);
                        }
                    }
                }
                None
            }
            "DeclareBoolOption" => {
                let def_opt = self.try_read_bracket_tokens();
                let opt_name = self.read_braced_or_word_text();
                let clean = opt_name.trim();
                if !clean.is_empty() {
                    if let Some(pkg_id) = self.current_active_pkg_id() {
                        let pkg_stem = pkg_id.split_once(':').map_or(pkg_id.as_str(), |(_, s)| s);
                        let is_true = def_opt
                            .map(|t| self.tokens_to_plain_text(&t))
                            .is_some_and(|s| s.trim() == "true");
                        let init = if is_true {
                            format!("\\newif\\if{pkg_stem}@{clean}\\{pkg_stem}@{clean}true")
                        } else {
                            format!("\\newif\\if{pkg_stem}@{clean}\\{pkg_stem}@{clean}false")
                        };
                        let init_toks = self.tokenize_tex_snippet(&init, span);
                        let true_code = self
                            .tokenize_tex_snippet(&format!("\\{pkg_stem}@{clean}true"), span);
                        self.set_internal_toks(
                            &format!("__ftx_declopt_{pkg_id}_{clean}"),
                            true_code,
                        );
                        self.append_csv_internal_str(
                            &format!("__ftx_declopt_list_{pkg_id}"),
                            clean,
                            span,
                        );
                        self.push_tokens(init_toks);
                    }
                }
                None
            }
            "DeclareStringOption" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                None
            }
            "SetupKeyvalOptions" => {
                let _ = self.read_macro_arg();
                None
            }
            "ProcessKeyvalOptions" => {
                let _ = self.consume_optional_star();
                if self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                }
                let proc_cs = self.interner.intern("ProcessOptions");
                self.handle_local_pkg_cmd(proc_cs, span)
            }
            "@options" => {
                let proc_cs = self.interner.intern("ProcessOptions");
                self.handle_local_pkg_cmd(proc_cs, span)
            }
            "DeclareOldFontCommand" => {
                let cmd_toks = self.read_macro_arg();
                let text_toks = self.read_macro_arg();
                let _math_toks = self.read_macro_arg();
                if let Some(tok) = cmd_toks.into_iter().find(|t| matches!(t.kind, TokenKind::ControlSeq(_))) {
                    if let TokenKind::ControlSeq(cid) = tok.kind {
                        if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                            let mid = self.macros.alloc(MacroDef {
                                name: cid,
                                param_count: 0,
                                prefix_tokens: Vec::new(),
                                param_delimiters: Vec::new(),
                                optional_default: None,
                                long: false,
                                outer: false,
                                protected: false,
                                body: text_toks,
                            });
                            self.eqtb.set_cs(cid, CsBinding::Macro(mid), true);
                        }
                    }
                }
                None
            }
            "DeclareFixedFont" => {
                let cmd_toks = self.read_macro_arg();
                for _ in 0..5 {
                    let _ = self.read_macro_arg();
                }
                if let Some(tok) = cmd_toks.into_iter().find(|t| matches!(t.kind, TokenKind::ControlSeq(_))) {
                    if let TokenKind::ControlSeq(cid) = tok.kind {
                        if matches!(self.eqtb.cs(cid), CsBinding::Undefined) {
                            let mid = self.macros.alloc(MacroDef {
                                name: cid,
                                param_count: 0,
                                prefix_tokens: Vec::new(),
                                param_delimiters: Vec::new(),
                                optional_default: None,
                                long: false,
                                outer: false,
                                protected: false,
                                body: Vec::new(),
                            });
                            self.eqtb.set_cs(cid, CsBinding::Macro(mid), true);
                        }
                    }
                }
                None
            }
            "DeclareMathSizes" | "@setsize" => {
                for _ in 0..4 {
                    let _ = self.read_macro_arg();
                }
                None
            }
            "@nomath" | "@warning" | "@latex@warning@no@line" => {
                let _ = self.read_macro_arg();
                None
            }
            "@settopoint" => {
                let arg = self.read_macro_arg();
                for t in arg {
                    if let TokenKind::ControlSeq(cid) = t.kind {
                        if let CsBinding::DimenDef(reg) = self.eqtb.cs(cid) {
                            let sp = self.eqtb.dimen(reg as usize).sp();
                            let whole = (sp / 65_536) * 65_536;
                            self.eqtb.set_dimen(reg as usize, Scaled::from_sp(whole), false);
                        }
                    }
                }
                None
            }
            "@ifdefinable" => {
                let _ = self.read_macro_arg();
                let code = self.read_macro_arg();
                self.push_tokens(code);
                None
            }
            "@definecounter" => {
                let cname = self.read_braced_or_word_text();
                let clean = cname.trim();
                if !clean.is_empty() {
                    let _ = self.ensure_latex_counter(clean);
                }
                None
            }
            "ClassInfo" | "PackageInfo" | "ClassWarningNoLine" | "PackageWarningNoLine" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                None
            }
            "AddToShipoutPicture" | "AddToShipoutPictureBG" => {
                let _ = self.consume_optional_star();
                let _ = self.read_macro_arg();
                None
            }
            "ClearShipoutPicture" => None,
            "protected@edef" => {
                let g = self.take_global_flag();
                self.handle_def(g, true);
                None
            }
            "protected@xdef" => {
                let _ = self.take_global_flag();
                self.handle_def(true, true);
                None
            }
            "protected@write" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
                None
            }
            "contentsmargin" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                None
            }
            "titlecontents" => {
                let _ = self.consume_optional_star();
                let _ = self.read_macro_arg();
                let _ = self.try_read_bracket_tokens();
                for _ in 0..4 {
                    let _ = self.read_macro_arg();
                }
                while self.try_read_bracket_tokens().is_some() {}
                None
            }
            "titlerule" => {
                let starred = self.consume_optional_star();
                let _ = self.try_read_bracket_tokens();
                if starred {
                    let _ = self.read_macro_arg();
                }
                None
            }
            "LoadClass" | "LoadClassWithOptions" => {
                let explicit_opts = if name == "LoadClass" {
                    self.try_read_bracket_tokens()
                        .map(|t| self.tokens_to_plain_text(&t))
                } else {
                    self.current_active_pkg_id()
                        .and_then(|id| self.get_internal_str(&format!("__ftx_opt_{id}")))
                };
                let cls_name = self.read_braced_or_word_text();
                self.consume_optional_release_date_bracket();
                self.apply_load_class_in_pkg(&cls_name, explicit_opts.as_deref(), span)
            }
            _ => None,
        }
    }

    fn apply_load_class_in_pkg(
        &mut self,
        class_name: &str,
        opt_str_opt: Option<&str>,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let cls_trimmed = class_name.trim();
        let cls_lower = cls_trimmed.to_ascii_lowercase();
        let mut combined_opts = self.get_internal_str("__ftx_class_opts").unwrap_or_default();
        if let Some(extra) = opt_str_opt.map(str::trim).filter(|s| !s.is_empty()) {
            if combined_opts.is_empty() {
                combined_opts = extra.to_string();
            } else {
                combined_opts = format!("{extra},{combined_opts}");
            }
            self.set_internal_str("__ftx_class_opts", &combined_opts, span);
        }

        // If `\LoadClass` names another local `.cls` not natively emulated, load it recursively!
        if !Self::is_emulated_class(&cls_lower)
            && self.mount_local_pkg_or_cls("cls", cls_trimmed, Some(&combined_opts), &[], span)
        {
            return None;
        }

        // Delegate to `\documentclass[<combined_opts>]{<cls_trimmed>}` cleanly via `prim_document_class`
        // by pushing the arguments on a tiny token frame and calling `prim_document_class(span)`.
        let saved_stack = core::mem::take(&mut self.input_stack);
        let arg_snip = if combined_opts.trim().is_empty() {
            format!("{{{cls_trimmed}}}")
        } else {
            format!("[{combined_opts}]{{{cls_trimmed}}}")
        };
        let arg_toks = self.tokenize_tex_snippet(&arg_snip, span);
        self.push_tokens(arg_toks);
        let res = self.prim_document_class(span);
        self.input_stack = saved_stack;
        res
    }

    pub(in crate::vm) fn is_emulated_class(cls_lower: &str) -> bool {
        matches!(
            cls_lower,
            "article"
                | "report"
                | "book"
                | "ieeetran"
                | "ieeeconf"
                | "acmart"
                | "revtex4-2"
                | "revtex4-1"
                | "revtex4"
                | "sigconf"
                | "amsart"
                | "llncs"
                | "elsarticle"
                | "svjour3"
                | "aa"
                | "mnras"
                | "scrartcl"
                | "iopart"
                | "eptcs"
                | "aastex63"
                | "aastex631"
                | "aastex62"
                | "aastex"
                | "emulateapj"
                | "imsart"
                | "jmlr"
                | "siamltex"
                | "siamart"
                | "siamart190516"
                | "ieeecolor"
                | "ifacconf"
                | "jhep"
                | "svjour"
                | "svjour2"
                | "svmult"
                | "new_tlp"
                | "jfpda"
                | "ieeetran4pscc"
                | "sig-alternate"
                | "sig-alternate-05-2015"
                | "sigplanconf"
                | "elsart"
                | "elsart3p"
                | "elsart5p"
                | "ws-ijmpa"
                | "ws-p8-50x6-00"
                | "pos"
                | "jinst"
                | "appolb"
                | "actapoly"
                | "mdpi"
                | "iopconfser"
                | "jpconf"
                | "spie"
                | "lncs"
                | "entcs"
                | "lipics-v2019"
                | "lipics-v2021"
                | "lipics"
                | "acmsmall"
                | "acmlarge"
                | "acmtog"
                | "sigchi"
                | "vgtc"
                | "standalone"
                | "subfiles"
                | "lmcs"
                | "ectjedit"
                | "eptcs-modified"
                | "zeus_paper"
                | "frontiersscns"
                | "ws-procs9x6"
                | "copernicus"
        )
    }

    // =========================================================================
    // Goal 2: Rich `\title`, `\author`, `\date`, `\thanks`, `\and` & `MakeTitle`
    // =========================================================================

    fn preview_tokens_without_thanks(&mut self, raw: &[Token]) -> String {
        let mut filtered = Vec::with_capacity(raw.len());
        let mut i = 0usize;
        while i < raw.len() {
            if let TokenKind::ControlSeq(cid) = raw[i].kind {
                let cname = self.interner.resolve(cid);
                if matches!(cname, "thanks" | "sthanks" | "titlenote" | "authornote") {
                    i += 1;
                    while i < raw.len()
                        && matches!(raw[i].kind, TokenKind::Char { cat: CatCode::Space, .. })
                    {
                        i += 1;
                    }
                    if i < raw.len() && matches!(raw[i].kind, TokenKind::Char { ch: '[', .. }) {
                        while i < raw.len() {
                            let ch_close = matches!(raw[i].kind, TokenKind::Char { ch: ']', .. });
                            i += 1;
                            if ch_close {
                                break;
                            }
                        }
                    }
                    while i < raw.len()
                        && matches!(raw[i].kind, TokenKind::Char { cat: CatCode::Space, .. })
                    {
                        i += 1;
                    }
                    if i < raw.len() && self.is_begin_group_token(&raw[i]) {
                        i += 1;
                        let mut depth = 1i32;
                        while i < raw.len() && depth > 0 {
                            if self.is_begin_group_token(&raw[i]) {
                                depth += 1;
                            } else if self.is_end_group_token(&raw[i]) {
                                depth -= 1;
                            }
                            i += 1;
                        }
                    }
                    continue;
                }
                if cname == "__ferritex_affil_row" {
                    filtered.push(Token::new(
                        TokenKind::ControlSeq(self.interner.intern("\\")),
                        raw[i].span,
                    ));
                    filtered.push(Token::new(
                        TokenKind::Char {
                            ch: '\u{1E}',
                            cat: CatCode::Other,
                        },
                        raw[i].span,
                    ));
                    i += 1;
                    continue;
                }
                if cname == "__ferritex_and_col" {
                    filtered.push(Token::new(
                        TokenKind::ControlSeq(self.interner.intern("and")),
                        raw[i].span,
                    ));
                    i += 1;
                    continue;
                }
            }
            filtered.push(raw[i]);
            i += 1;
        }
        let saved_stack = core::mem::take(&mut self.input_stack);
        self.open_group();
        let exp = self.expand_token_vec(filtered);
        let txt = self.tokens_to_plain_text(&exp);
        self.close_group();
        self.input_stack = saved_stack;
        txt
    }

    pub(in crate::vm) fn set_title_tokens(&mut self, raw: Vec<Token>, span: SourceSpan) {
        let preview = self.preview_tokens_without_thanks(&raw);
        let non_empty_preview = if preview.is_empty() && !raw.is_empty() {
            String::from(" ")
        } else {
            preview
        };
        self.title_text = non_empty_preview.clone();
        self.set_internal_toks("__ftx_title_toks", raw);
        self.set_internal_str("__ftx_title_sync", &non_empty_preview, span);
    }

    pub(in crate::vm) fn set_date_tokens(&mut self, raw: Vec<Token>, span: SourceSpan) {
        let preview = self.preview_tokens_without_thanks(&raw);
        self.date_text = preview.clone();
        self.set_internal_toks("__ftx_date_toks", raw);
        self.set_internal_str("__ftx_date_sync", &preview, span);
    }

    fn looks_like_affil_index_opt(opt_str: &str) -> bool {
        let s = opt_str.trim();
        if s.is_empty() || s.len() > 12 || s.contains(' ') {
            return false;
        }
        s.split(',').all(|part| {
            let p = part.trim();
            !p.is_empty()
                && (p.chars().all(|c| c.is_ascii_digit() || matches!(c, '*' | '†' | '‡' | '§'))
                    || (p.len() == 1 && p.chars().all(|c| c.is_ascii_alphabetic())))
        })
    }

    fn should_append_multiple_authors(&mut self, has_affil_idx_opt: bool) -> bool {
        if self.in_local_pkg_or_cls() {
            return false;
        }
        let has_existing = self
            .get_internal_toks("__ftx_author_toks")
            .is_some_and(|t| !t.is_empty())
            && !self.author_text.trim().is_empty();
        if !has_existing {
            return false;
        }
        if has_affil_idx_opt {
            return true;
        }
        if self.eqtb.count(CountReg::STANDARD_CLASS) == 0 {
            return true;
        }
        self.get_internal_str("__ftx_multi_author_pkg")
            .is_some_and(|v| v == "1")
    }

    pub(in crate::vm) fn set_or_append_author_tokens(
        &mut self,
        opt_toks: Option<Vec<Token>>,
        mut raw: Vec<Token>,
        force_append_sep: Option<&str>,
        span: SourceSpan,
    ) {
        let mut has_affil_idx = false;
        if let Some(opt) = opt_toks {
            let opt_plain = self.tokens_to_plain_text(&opt);
            if Self::looks_like_affil_index_opt(&opt_plain) {
                has_affil_idx = true;
                let sup = self.tokenize_tex_snippet(
                    &format!("$^{{\\mathrm{{{}}}}}$", opt_plain.trim()),
                    span,
                );
                raw.extend(sup);
            }
        }

        let append = force_append_sep.is_some() || self.should_append_multiple_authors(has_affil_idx);
        let next_toks = if append {
            let mut cur = self.get_internal_toks("__ftx_author_toks").unwrap_or_default();
            if !cur.is_empty() {
                if let Some(sep_snip) = force_append_sep {
                    cur.extend(self.tokenize_tex_snippet(sep_snip, span));
                } else {
                    let and_cs = self.interner.intern("__ferritex_and_col");
                    cur.push(Token::new(TokenKind::ControlSeq(and_cs), span));
                }
            }
            cur.extend(raw);
            cur
        } else {
            raw
        };
        let preview = self.preview_tokens_without_thanks(&next_toks);
        self.author_text = preview.clone();
        self.set_internal_toks("__ftx_author_toks", next_toks);
        self.set_internal_str("__ftx_author_sync", &preview, span);
    }

    pub(in crate::vm) fn append_affiliation_tokens(
        &mut self,
        opt_toks: Option<Vec<Token>>,
        mut raw: Vec<Token>,
        span: SourceSpan,
    ) {
        if let Some(opt) = opt_toks {
            let opt_plain = self.tokens_to_plain_text(&opt);
            if Self::looks_like_affil_index_opt(&opt_plain) {
                let mut pre = self.tokenize_tex_snippet(
                    &format!("$^{{\\mathrm{{{}}}}}$", opt_plain.trim()),
                    span,
                );
                pre.append(&mut raw);
                raw = pre;
            }
        }
        let row_preview = self.preview_tokens_without_thanks(&raw);
        let trimmed = row_preview.trim();
        if trimmed.is_empty() {
            return;
        }
        // Sync legacy `author_text` if an external caller modified `author_text` directly.
        let sync_matches = self
            .get_internal_str("__ftx_author_sync")
            .is_some_and(|s| s == self.author_text);
        let mut cur = if sync_matches {
            self.get_internal_toks("__ftx_author_toks").unwrap_or_default()
        } else if !self.author_text.is_empty() {
            Self::str_to_tokens(&self.author_text, span)
        } else {
            Vec::new()
        };

        if self.author_text.contains(trimmed) {
            return;
        }
        let aff_cs = self.interner.intern("__ferritex_affil_row");
        cur.push(Token::new(TokenKind::ControlSeq(aff_cs), span));
        cur.extend(raw);

        if !self.author_text.is_empty() {
            self.author_text.push('\n');
        }
        self.author_text.push('\u{1E}');
        self.author_text.push_str(trimmed);
        let updated_author = self.author_text.clone();
        self.set_internal_toks("__ftx_author_toks", cur);
        self.set_internal_str("__ftx_author_sync", &updated_author, span);
    }

    pub(in crate::vm) fn fnsymbol_marker(idx: usize) -> String {
        match idx {
            1 => String::from("*"),
            2 => String::from("\u{2020}"),
            3 => String::from("\u{2021}"),
            4 => String::from("\u{00a7}"),
            5 => String::from("\u{00b6}"),
            6 => String::from("\u{2016}"),
            7 => String::from("**"),
            8 => String::from("\u{2020}\u{2020}"),
            9 => String::from("\u{2021}\u{2021}"),
            _ => format!("*{}", idx),
        }
    }

    pub(in crate::vm) fn in_maketitle_eval(&mut self) -> bool {
        self.get_internal_str("__ftx_in_maketitle_eval")
            .is_some_and(|v| v == "1")
    }

    pub(in crate::vm) fn emit_thanks_in_eval(
        &mut self,
        body: Vec<Token>,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let idx = self
            .get_internal_str("__ftx_thanks_idx")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0)
            + 1;
        self.set_internal_str("__ftx_thanks_idx", &idx.to_string(), span);
        self.set_internal_toks(&format!("__ftx_thanks_body_{idx}"), body);
        Some(StomachCommand::Footnote {
            marker: format!("\x01thanks:{idx}"),
            inline_superscript: true,
            text: String::new(),
            font_size: Scaled::ZERO,
            span,
        })
    }

    fn classify_rich_font(&self, fk: FontKey, default_italic: bool, base_size: Scaled) -> (RichStyleKind, u16) {
        let scale = if base_size.sp() > 0 && fk.size_sp.sp() > 0 {
            ((fk.size_sp.sp() as i64 * 1000 + (base_size.sp() as i64 / 2)) / (base_size.sp() as i64))
                .clamp(250, 4000) as u16
        } else {
            1000
        };
        if self.fonts.slot_tfm_name(fk.tfm_id).starts_with("tc") {
            return (RichStyleKind::Ts1(fk.tfm_id), scale);
        }
        let style = match fk.style {
            FontStyle::MathSymbol | FontStyle::MathItalic | FontStyle::MathExtension => {
                RichStyleKind::MathSym(fk.style)
            }
            FontStyle::Roman => {
                if default_italic {
                    RichStyleKind::Roman
                } else {
                    RichStyleKind::Inherit
                }
            }
            FontStyle::Italic => {
                if default_italic {
                    RichStyleKind::Inherit
                } else {
                    RichStyleKind::Italic
                }
            }
            FontStyle::Bold => RichStyleKind::Bold,
            FontStyle::BoldItalic => RichStyleKind::BoldItalic,
            FontStyle::Typewriter => RichStyleKind::Typewriter,
        };
        (style, scale)
    }

    fn push_text_char_to_inlines(
        items: &mut Vec<TitleInline>,
        ch: char,
        style: RichStyleKind,
        scale_permille: u16,
        color_rgba: Option<u32>,
    ) {
        // Compose combining accents onto the preceding character if applicable.
        if ('\u{0300}'..='\u{036F}').contains(&ch) {
            if let Some(TitleInline::Text { text, .. }) = items.last_mut() {
                if let Some(prev) = text.pop() {
                    if let Some(comp) = try_compose_title_accent(prev, ch) {
                        text.push(comp);
                        return;
                    }
                    text.push(prev);
                }
            }
        }
        if let Some(TitleInline::Text {
            text,
            style: last_style,
            scale_permille: last_scale,
            color_rgba: last_col,
        }) = items.last_mut()
        {
            if *last_style == style && *last_scale == scale_permille && *last_col == color_rgba {
                text.push(ch);
                return;
            }
        }
        let mut text = String::with_capacity(8);
        text.push(ch);
        items.push(TitleInline::Text {
            text,
            style,
            scale_permille,
            color_rgba,
        });
    }

    fn eval_tokens_to_inlines(
        &mut self,
        tokens: Vec<Token>,
        base_size: Scaled,
        default_italic: bool,
        span: SourceSpan,
    ) -> Vec<TitleInline> {
        if tokens.is_empty() {
            return Vec::new();
        }
        let saved_stack = core::mem::take(&mut self.input_stack);
        let saved_hmode = self.in_hmode_hint;
        let saved_box_nest = core::mem::take(&mut self.box_nest);
        let saved_pending_ends = core::mem::take(&mut self.pending_box_ends);
        let default_color = self.eqtb.color_rgba();

        self.open_group();
        let start_style = if default_italic {
            FontStyle::Italic
        } else {
            FontStyle::Roman
        };
        let start_fk = FontKey::styled(start_style, base_size);
        self.eqtb.set_font(start_fk, false);
        let base_em = self.fonts.em_quad(start_fk);
        self.in_hmode_hint = true;
        self.push_tokens(tokens);

        let mut items: Vec<TitleInline> = Vec::new();
        let mut safety = 0usize;

        while !self.input_stack.is_empty() && safety < 16_384 {
            safety += 1;
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            match cmd {
                StomachCommand::Char {
                    ch,
                    font,
                    color_rgba,
                    ..
                } => {
                    let (st, sc) = self.classify_rich_font(font, default_italic, base_size);
                    let col = (color_rgba != default_color).then_some(color_rgba);
                    Self::push_text_char_to_inlines(&mut items, ch, st, sc, col);
                }
                StomachCommand::Space { non_breaking, .. } => {
                    if non_breaking
                        || (!items.is_empty()
                            && !matches!(items.last(), Some(TitleInline::Space { .. } | TitleInline::LineBreak { .. })))
                    {
                        items.push(TitleInline::Space { non_breaking });
                    }
                }
                StomachCommand::HSkip { glue, .. } => {
                    let em_permille = if glue.stretch == Scaled::ZERO
                        && glue.shrink == Scaled::ZERO
                        && base_em.sp() > 0
                        && (glue.width == base_em || glue.width == base_em + base_em)
                    {
                        if glue.width == base_em { 1000 } else { 2000 }
                    } else {
                        0
                    };
                    items.push(TitleInline::HSkip { glue, em_permille });
                }
                StomachCommand::HKern { width } => {
                    items.push(TitleInline::HKern { width });
                }
                StomachCommand::ItalicCorrection => items.push(TitleInline::ItalicCorrection),
                StomachCommand::MaybeItalicCorrection => {
                    items.push(TitleInline::MaybeItalicCorrection);
                }
                StomachCommand::DiscretionaryHyphen { .. } => {
                    items.push(TitleInline::DiscretionaryHyphen);
                }
                StomachCommand::HRule {
                    width_opt: Some(_), ..
                } => {
                    // Emitted by `\_` / `\textunderscore` (`\kern.06em\vbox{\hrule width.3em}`).
                    if matches!(items.last(), Some(TitleInline::HKern { .. })) {
                        items.pop();
                    }
                    items.push(TitleInline::UnderscoreRule);
                }
                StomachCommand::ForceLineBreak { extra_vspace, .. } => {
                    while matches!(items.last(), Some(TitleInline::Space { non_breaking: false })) {
                        items.pop();
                    }
                    items.push(TitleInline::LineBreak { extra_vspace });
                }
                StomachCommand::InlineMath { formula, .. } => {
                    if !formula.list.is_empty() {
                        items.push(TitleInline::Math(formula));
                    }
                }
                StomachCommand::DisplayMath { rows, env, .. } => {
                    let mut combined = Vec::new();
                    for r in rows {
                        for cell in r.cells {
                            combined.extend(cell);
                        }
                    }
                    if !combined.is_empty() {
                        items.push(TitleInline::Math(MathFormula {
                            list: combined,
                            env,
                        }));
                    }
                }
                StomachCommand::CodeInline { text, .. } => {
                    for ch in text.chars() {
                        Self::push_text_char_to_inlines(
                            &mut items,
                            ch,
                            RichStyleKind::Typewriter,
                            1000,
                            None,
                        );
                    }
                }
                StomachCommand::Footnote {
                    marker,
                    inline_superscript,
                    text,
                    ..
                } => {
                    if let Some(idx_s) = marker.strip_prefix("\x01thanks:") {
                        if let Ok(idx) = idx_s.parse::<usize>() {
                            let sym = Self::fnsymbol_marker(idx);
                            let body = self
                                .get_internal_toks(&format!("__ftx_thanks_body_{idx}"))
                                .unwrap_or_default();
                            let fn_pt = Scaled::from_pt_f64((self.base_font_pt - 2.0).max(7.0));
                            let fn_items = self.eval_tokens_to_inlines(body, fn_pt, false, span);
                            items.push(TitleInline::Thanks {
                                marker: sym,
                                items: fn_items,
                            });
                        }
                    } else if inline_superscript && !text.trim().is_empty() {
                        items.push(TitleInline::Thanks {
                            marker,
                            items: Self::plain_str_to_inlines(text.trim()),
                        });
                    }
                }
                _ => {}
            }
        }

        while matches!(items.last(), Some(TitleInline::Space { non_breaking: false })) {
            items.pop();
        }

        self.close_group();
        self.pending_box_ends = saved_pending_ends;
        self.box_nest = saved_box_nest;
        self.in_hmode_hint = saved_hmode;
        self.input_stack = saved_stack;
        items
    }

    pub(in crate::vm) fn plain_str_to_inlines(s: &str) -> Vec<TitleInline> {
        let mut out = Vec::new();
        for (li, line) in s.split('\n').enumerate() {
            if li > 0 {
                out.push(TitleInline::LineBreak {
                    extra_vspace: Scaled::ZERO,
                });
            }
            for ch in line.chars() {
                if ch == ' ' {
                    if !out.is_empty()
                        && !matches!(
                            out.last(),
                            Some(TitleInline::Space { .. } | TitleInline::LineBreak { .. })
                        )
                    {
                        out.push(TitleInline::Space {
                            non_breaking: false,
                        });
                    }
                } else if ch == '\u{2003}' {
                    out.push(TitleInline::HSkip {
                        glue: GlueSpec::ZERO,
                        em_permille: 1000,
                    });
                } else {
                    Self::push_text_char_to_inlines(&mut out, ch, RichStyleKind::Inherit, 1000, None);
                }
            }
        }
        while matches!(out.last(), Some(TitleInline::Space { non_breaking: false })) {
            out.pop();
        }
        out
    }

    fn inlines_to_plain_string(items: &[TitleInline]) -> String {
        let mut s = String::new();
        for it in items {
            match it {
                TitleInline::Text { text, .. } => s.push_str(text),
                TitleInline::Space { .. } | TitleInline::HSkip { .. } => {
                    if !s.ends_with(' ') && !s.is_empty() {
                        s.push(' ');
                    }
                }
                TitleInline::LineBreak { .. } => s.push('\n'),
                TitleInline::UnderscoreRule => s.push('_'),
                TitleInline::Math(_) => s.push_str("$math$"),
                _ => {}
            }
        }
        s.trim().to_string()
    }

    fn eval_tokens_to_author_block(
        &mut self,
        tokens: Vec<Token>,
        author_size: Scaled,
        span: SourceSpan,
    ) -> (AuthorBlock, String) {
        if tokens.is_empty() {
            return (AuthorBlock::default(), String::new());
        }
        // First expand top-level user macros while keeping unexpandable commands (`\and`, `\\`,
        // `\textbf`, `$...$`, `\thanks`, `\__ferritex_affil_row`, `\IEEEauthorblockA`, etc.) intact,
        // or split during streaming VM evaluation!
        // Streaming VM evaluation handles `\newcommand{\myauthors}{A \and B}\author{\myauthors}`!
        let saved_stack = core::mem::take(&mut self.input_stack);
        let saved_hmode = self.in_hmode_hint;
        let saved_box_nest = core::mem::take(&mut self.box_nest);
        let saved_pending_ends = core::mem::take(&mut self.pending_box_ends);
        let default_color = self.eqtb.color_rgba();

        self.open_group();
        let roman_fk = FontKey::styled(FontStyle::Roman, author_size);
        let italic_fk = FontKey::styled(FontStyle::Italic, author_size);
        self.eqtb.set_font(roman_fk, false);
        let base_em = self.fonts.em_quad(roman_fk);
        self.in_hmode_hint = true;
        self.push_tokens(tokens);

        let mut columns: Vec<Vec<AuthorRow>> = vec![Vec::new()];
        let mut cur_items: Vec<TitleInline> = Vec::new();
        let mut cur_is_affil = false;
        let mut safety = 0usize;

        let flush_row = |cols: &mut Vec<Vec<AuthorRow>>,
                         items: &mut Vec<TitleInline>,
                         is_affil: bool| {
            while matches!(items.last(), Some(TitleInline::Space { non_breaking: false })) {
                items.pop();
            }
            while matches!(items.first(), Some(TitleInline::Space { non_breaking: false })) {
                items.remove(0);
            }
            if !items.is_empty() {
                let plain_text = Self::inlines_to_plain_string(items);
                cols.last_mut().unwrap().push(AuthorRow {
                    items: core::mem::take(items),
                    is_affiliation: is_affil,
                    plain_text,
                });
            }
        };

        while !self.input_stack.is_empty() && safety < 16_384 {
            safety += 1;
            let Some(cmd) = self.next_stomach_command() else {
                break;
            };
            match cmd {
                StomachCommand::Char {
                    ch,
                    font,
                    color_rgba,
                    ..
                } => {
                    if ch == '\u{1D}' {
                        flush_row(&mut columns, &mut cur_items, cur_is_affil);
                        cur_is_affil = false;
                        self.eqtb.set_font(roman_fk, false);
                        continue;
                    }
                    if ch == '\u{1E}' {
                        flush_row(&mut columns, &mut cur_items, cur_is_affil);
                        cur_is_affil = true;
                        self.eqtb.set_font(italic_fk, false);
                        continue;
                    }
                    if ch == '\u{1F}' {
                        flush_row(&mut columns, &mut cur_items, cur_is_affil);
                        if !columns.last().unwrap().is_empty() {
                            columns.push(Vec::new());
                        }
                        cur_is_affil = false;
                        self.eqtb.set_font(roman_fk, false);
                        continue;
                    }
                    let (st, sc) = self.classify_rich_font(font, cur_is_affil, author_size);
                    let col = (color_rgba != default_color).then_some(color_rgba);
                    Self::push_text_char_to_inlines(&mut cur_items, ch, st, sc, col);
                }
                StomachCommand::Space { non_breaking, .. } => {
                    if non_breaking
                        || (!cur_items.is_empty()
                            && !matches!(cur_items.last(), Some(TitleInline::Space { .. })))
                    {
                        cur_items.push(TitleInline::Space { non_breaking });
                    }
                }
                StomachCommand::HSkip { glue, .. } => {
                    let em_permille = if glue.stretch == Scaled::ZERO
                        && glue.shrink == Scaled::ZERO
                        && base_em.sp() > 0
                        && (glue.width == base_em || glue.width == base_em + base_em)
                    {
                        if glue.width == base_em { 1000 } else { 2000 }
                    } else {
                        0
                    };
                    cur_items.push(TitleInline::HSkip { glue, em_permille });
                }
                StomachCommand::HKern { width } => {
                    cur_items.push(TitleInline::HKern { width });
                }
                StomachCommand::ItalicCorrection => cur_items.push(TitleInline::ItalicCorrection),
                StomachCommand::MaybeItalicCorrection => {
                    cur_items.push(TitleInline::MaybeItalicCorrection);
                }
                StomachCommand::DiscretionaryHyphen { .. } => {
                    cur_items.push(TitleInline::DiscretionaryHyphen);
                }
                StomachCommand::HRule {
                    width_opt: Some(_), ..
                } => {
                    if matches!(cur_items.last(), Some(TitleInline::HKern { .. })) {
                        cur_items.pop();
                    }
                    cur_items.push(TitleInline::UnderscoreRule);
                }
                StomachCommand::ForceLineBreak { .. } | StomachCommand::EndParagraph { .. } => {
                    flush_row(&mut columns, &mut cur_items, cur_is_affil);
                    // A `\\` inside regular `\author{Alice \\ Dept}` stays non-italic unless marked
                    // as affiliation; inside an affiliation block (`\address{Line1 \\ Line2}`) it
                    // stays italic!
                }
                StomachCommand::InlineMath { formula, .. } => {
                    if !formula.list.is_empty() {
                        cur_items.push(TitleInline::Math(formula));
                    }
                }
                StomachCommand::DisplayMath { rows, env, .. } => {
                    let mut combined = Vec::new();
                    for r in rows {
                        for cell in r.cells {
                            combined.extend(cell);
                        }
                    }
                    if !combined.is_empty() {
                        cur_items.push(TitleInline::Math(MathFormula {
                            list: combined,
                            env,
                        }));
                    }
                }
                StomachCommand::CodeInline { text, .. } => {
                    for ch in text.chars() {
                        Self::push_text_char_to_inlines(
                            &mut cur_items,
                            ch,
                            RichStyleKind::Typewriter,
                            1000,
                            None,
                        );
                    }
                }
                StomachCommand::Footnote {
                    marker,
                    inline_superscript,
                    text,
                    ..
                } => {
                    if let Some(idx_s) = marker.strip_prefix("\x01thanks:") {
                        if let Ok(idx) = idx_s.parse::<usize>() {
                            let sym = Self::fnsymbol_marker(idx);
                            let body = self
                                .get_internal_toks(&format!("__ftx_thanks_body_{idx}"))
                                .unwrap_or_default();
                            let fn_pt = Scaled::from_pt_f64((self.base_font_pt - 2.0).max(7.0));
                            let fn_items = self.eval_tokens_to_inlines(body, fn_pt, false, span);
                            cur_items.push(TitleInline::Thanks {
                                marker: sym,
                                items: fn_items,
                            });
                        }
                    } else if inline_superscript && !text.trim().is_empty() {
                        cur_items.push(TitleInline::Thanks {
                            marker,
                            items: Self::plain_str_to_inlines(text.trim()),
                        });
                    }
                }
                _ => {}
            }
        }
        flush_row(&mut columns, &mut cur_items, cur_is_affil);
        columns.retain(|c| !c.is_empty());

        self.close_group();
        self.pending_box_ends = saved_pending_ends;
        self.box_nest = saved_box_nest;
        self.in_hmode_hint = saved_hmode;
        self.input_stack = saved_stack;

        let mut flat = String::new();
        for (ci, col) in columns.iter().enumerate() {
            if ci > 0 {
                flat.push('\u{1F}');
            }
            for (ri, row) in col.iter().enumerate() {
                if ri > 0 {
                    flat.push('\n');
                }
                if row.is_affiliation {
                    flat.push('\u{1E}');
                }
                flat.push_str(&row.plain_text);
            }
        }
        (AuthorBlock { columns }, flat)
    }

    pub(in crate::vm) fn plain_author_to_block(author: &str) -> AuthorBlock {
        let mut columns = Vec::new();
        for col in author.split('\u{1F}') {
            let mut rows = Vec::new();
            for row in col.split('\n') {
                let (is_affil, txt) = match row.strip_prefix('\u{1E}') {
                    Some(aff) => (true, aff.trim()),
                    None => (false, row.trim()),
                };
                if !txt.is_empty() {
                    rows.push(AuthorRow {
                        items: Self::plain_str_to_inlines(txt),
                        is_affiliation: is_affil,
                        plain_text: txt.to_string(),
                    });
                }
            }
            if !rows.is_empty() {
                columns.push(rows);
            }
        }
        AuthorBlock { columns }
    }

    /// Build `StomachCommand::MakeTitle` with pre-evaluated rich title, author, and date content.
    pub(in crate::vm) fn make_title_command(&mut self, span: SourceSpan) -> StomachCommand {
        let class_pt = self.eqtb.count(CountReg::CLASS_PT);
        let cls_kind = self.eqtb.count(4238) & 0xFF;
        let title_pt = match cls_kind {
            1 => 24.0,
            5 => match class_pt {
                11 => 11.0,
                12 => 12.0,
                _ => 10.0,
            },
            6 => 14.4,
            _ => latex_size_pt(class_pt, LatexSize::Large3).0,
        };
        let author_pt = match cls_kind {
            1 => 11.0,
            5 => 8.0,
            6 => 10.0,
            _ => latex_size_pt(class_pt, LatexSize::Large).0,
        };
        let date_pt = latex_size_pt(class_pt, LatexSize::Large).0;

        self.set_internal_str("__ftx_in_maketitle_eval", "1", span);
        self.set_internal_str("__ftx_thanks_idx", "0", span);

        let title_synced = self
            .get_internal_str("__ftx_title_sync")
            .is_some_and(|s| s == self.title_text);
        let rich_title = if title_synced {
            let toks = self.get_internal_toks("__ftx_title_toks").unwrap_or_default();
            self.eval_tokens_to_inlines(toks, Scaled::from_pt_f64(title_pt), false, span)
        } else {
            Self::plain_str_to_inlines(self.title_text.trim())
        };

        let author_synced = self
            .get_internal_str("__ftx_author_sync")
            .is_some_and(|s| s == self.author_text);
        let (rich_author, evaluated_author_str) = if author_synced {
            let toks = self.get_internal_toks("__ftx_author_toks").unwrap_or_default();
            self.eval_tokens_to_author_block(toks, Scaled::from_pt_f64(author_pt), span)
        } else {
            (
                Self::plain_author_to_block(&self.author_text),
                self.author_text.clone(),
            )
        };
        if !evaluated_author_str.is_empty() {
            self.author_text = evaluated_author_str.clone();
            self.set_internal_str("__ftx_author_sync", &evaluated_author_str, span);
        }

        let date_synced = self
            .get_internal_str("__ftx_date_sync")
            .is_some_and(|s| s == self.date_text);
        let rich_date = if date_synced {
            let toks = self.get_internal_toks("__ftx_date_toks").unwrap_or_default();
            self.eval_tokens_to_inlines(toks, Scaled::from_pt_f64(date_pt), false, span)
        } else {
            Self::plain_str_to_inlines(self.date_text.trim())
        };

        self.set_internal_str("__ftx_in_maketitle_eval", "0", span);

        StomachCommand::MakeTitle {
            title: self.title_text.clone(),
            author: self.author_text.clone(),
            date: self.date_text.clone(),
            rich_title,
            rich_author,
            rich_date,
            span,
        }
    }
}

fn try_compose_title_accent(base: char, comb: char) -> Option<char> {
    let b = if base == '\u{0131}' { 'i' } else { base };
    Some(match (b, comb) {
        ('a', '\u{0300}') => '\u{00e0}', ('A', '\u{0300}') => '\u{00c0}',
        ('e', '\u{0300}') => '\u{00e8}', ('E', '\u{0300}') => '\u{00c8}',
        ('i', '\u{0300}') => '\u{00ec}', ('I', '\u{0300}') => '\u{00cc}',
        ('o', '\u{0300}') => '\u{00f2}', ('O', '\u{0300}') => '\u{00d2}',
        ('u', '\u{0300}') => '\u{00f9}', ('U', '\u{0300}') => '\u{00d9}',
        ('a', '\u{0301}') => '\u{00e1}', ('A', '\u{0301}') => '\u{00c1}',
        ('c', '\u{0301}') => '\u{0107}', ('C', '\u{0301}') => '\u{0106}',
        ('e', '\u{0301}') => '\u{00e9}', ('E', '\u{0301}') => '\u{00c9}',
        ('i', '\u{0301}') => '\u{00ed}', ('I', '\u{0301}') => '\u{00cd}',
        ('n', '\u{0301}') => '\u{0144}', ('N', '\u{0301}') => '\u{0143}',
        ('o', '\u{0301}') => '\u{00f3}', ('O', '\u{0301}') => '\u{00d3}',
        ('s', '\u{0301}') => '\u{015b}', ('S', '\u{0301}') => '\u{015a}',
        ('u', '\u{0301}') => '\u{00fa}', ('U', '\u{0301}') => '\u{00da}',
        ('y', '\u{0301}') => '\u{00fd}', ('Y', '\u{0301}') => '\u{00dd}',
        ('z', '\u{0301}') => '\u{017a}', ('Z', '\u{0301}') => '\u{0179}',
        ('a', '\u{0302}') => '\u{00e2}', ('A', '\u{0302}') => '\u{00c2}',
        ('e', '\u{0302}') => '\u{00ea}', ('E', '\u{0302}') => '\u{00ca}',
        ('i', '\u{0302}') => '\u{00ee}', ('I', '\u{0302}') => '\u{00ce}',
        ('o', '\u{0302}') => '\u{00f4}', ('O', '\u{0302}') => '\u{00d4}',
        ('u', '\u{0302}') => '\u{00fb}', ('U', '\u{0302}') => '\u{00db}',
        ('a', '\u{0303}') => '\u{00e3}', ('A', '\u{0303}') => '\u{00c3}',
        ('n', '\u{0303}') => '\u{00f1}', ('N', '\u{0303}') => '\u{00d1}',
        ('o', '\u{0303}') => '\u{00f5}', ('O', '\u{0303}') => '\u{00d5}',
        ('a', '\u{0308}') => '\u{00e4}', ('A', '\u{0308}') => '\u{00c4}',
        ('e', '\u{0308}') => '\u{00eb}', ('E', '\u{0308}') => '\u{00cb}',
        ('i', '\u{0308}') => '\u{00ef}', ('I', '\u{0308}') => '\u{00cf}',
        ('o', '\u{0308}') => '\u{00f6}', ('O', '\u{0308}') => '\u{00d6}',
        ('u', '\u{0308}') => '\u{00fc}', ('U', '\u{0308}') => '\u{00dc}',
        ('a', '\u{030a}') => '\u{00e5}', ('A', '\u{030a}') => '\u{00c5}',
        ('o', '\u{030b}') => '\u{0151}', ('O', '\u{030b}') => '\u{0150}',
        ('u', '\u{030b}') => '\u{0171}', ('U', '\u{030b}') => '\u{0170}',
        ('c', '\u{030c}') => '\u{010d}', ('C', '\u{030c}') => '\u{010c}',
        ('r', '\u{030c}') => '\u{0159}', ('R', '\u{030c}') => '\u{0158}',
        ('s', '\u{030c}') => '\u{0161}', ('S', '\u{030c}') => '\u{0160}',
        ('z', '\u{030c}') => '\u{017e}', ('Z', '\u{030c}') => '\u{017d}',
        ('c', '\u{0327}') => '\u{00e7}', ('C', '\u{0327}') => '\u{00c7}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_vfs::MemoryVfs;

    fn run_vm_doc(vfs: &MemoryVfs, src: &[u8]) -> (String, Vec<StomachCommand>, Vec<VmDiagnostic>) {
        let eqtb = Eqtb::new();
        let mut interner = SymbolInterner::new();
        let mut macros = MacroArena::new();
        let mut fonts = FontSystem::load_from_vfs(vfs);
        let mut hyphen = HyphenationDict::new();
        let mut vm = TexVm::new(eqtb, &mut interner, &mut macros, &mut fonts, &mut hyphen, vfs);
        vm.mount_main_source(Arc::from(src), 0, 1);

        let mut text = String::new();
        let mut cmds = Vec::new();
        while let Some(cmd) = vm.next_stomach_command() {
            match &cmd {
                StomachCommand::Char { ch, .. } => text.push(*ch),
                StomachCommand::Space { .. } => {
                    if !text.ends_with(' ') {
                        text.push(' ');
                    }
                }
                StomachCommand::EndDocument => {
                    cmds.push(cmd);
                    break;
                }
                _ => {}
            }
            cmds.push(cmd);
        }
        (text, cmds, vm.diagnostics)
    }

    #[test]
    fn local_sty_and_cls_execute_options_hooks_cycles_and_restore_catcode() {
        let vfs = MemoryVfs::new();
        vfs.insert_file(
            "cycle_a.sty",
            &br#"\ProvidesPackage{cycle_a}
\RequirePackage{cycle_b}
\newcommand{\fromA}{AOK}
"#[..],
        );
        vfs.insert_file(
            "cycle_b.sty",
            &br#"\ProvidesPackage{cycle_b}
\RequirePackage{cycle_a}
\newcommand{\fromB}{\fromA-BOK}
"#[..],
        );
        vfs.insert_file(
            "mymacros.sty",
            &br#"\NeedsTeXFormat{LaTeX2e}
\ProvidesPackage{mymacros}[2026/12/03 Test]
\def\@secret{ATOK}
\DeclareOption{fast}{\newcommand{\modeval}{FAST}}
\DeclareOption*{\expandafter\newcommand\expandafter\unkopt\expandafter{\CurrentOption}}
\ExecuteOptions{}
\ProcessOptions*
\newcommand{\myname}{LOCALMACROWORKS}
\AtEndOfPackage{\newcommand{\pkgend}{\@secret}}
\endinput
\BOOM_IF_READ_PAST_ENDINPUT
"#[..],
        );
        vfs.insert_file(
            "myconf.cls",
            &br#"\ProvidesClass{myconf}[2026/12/03 Custom Class]
\PassOptionsToPackage{fast,customflag}{mymacros}
\LoadClass[11pt]{article}
\RequirePackage{cycle_a,mymacros}
\newcommand{\clsbanner}{CLSBANNER}
"#[..],
        );

        let src = br#"\documentclass{myconf}
\usepackage{mymacros}
\begin{document}
|\myname|\modeval|\unkopt|\pkgend|\clsbanner|\fromB|\the\catcode`\@|
\end{document}
"#;
        let (out, _, diags) = run_vm_doc(&vfs, src);
        let errors: Vec<_> = diags.iter().filter(|d| d.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");
        assert!(
            !diags.iter().any(|d| d.message.contains("not supported")),
            "unexpected unsupported warnings: {diags:?}"
        );
        assert!(
            out.contains("|LOCALMACROWORKS|FAST|customflag|ATOK|CLSBANNER|AOK-BOK|12|"),
            "unexpected output: {out}"
        );
    }

    #[test]
    fn maketitle_command_preserves_math_fonts_and_thanks() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass{article}
\title{Bounds on $\alpha^2$ via \textbf{Bold} and \textit{Italic} \texttt{Code}}
\newcommand{\latecmd}{LATE}
\author{Alice \latecmd\thanks{Grant $G_1$.}\\Dept.\ of Math \and Bob}
\date{May $2^3$, 2026}
\begin{document}
\maketitle
\end{document}
"#;
        let (_, cmds, diags) = run_vm_doc(&vfs, src);
        let errors: Vec<_> = diags.iter().filter(|d| d.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");

        let mt = cmds
            .iter()
            .find_map(|c| match c {
                StomachCommand::MakeTitle {
                    rich_title,
                    rich_author,
                    rich_date,
                    ..
                } => Some((rich_title, rich_author, rich_date)),
                _ => None,
            })
            .expect("MakeTitle emitted");

        assert!(mt.0.iter().any(|it| matches!(it, TitleInline::Math(_))));
        assert!(mt.0.iter().any(|it| matches!(
            it,
            TitleInline::Text {
                text,
                style: RichStyleKind::Bold,
                ..
            } if text == "Bold"
        )));
        assert!(mt.0.iter().any(|it| matches!(
            it,
            TitleInline::Text {
                text,
                style: RichStyleKind::Italic,
                ..
            } if text == "Italic"
        )));
        assert!(mt.0.iter().any(|it| matches!(
            it,
            TitleInline::Text {
                text,
                style: RichStyleKind::Typewriter,
                ..
            } if text == "Code"
        )));
        assert_eq!(mt.1.columns.len(), 2);
        assert_eq!(mt.1.columns[0].len(), 2);
        assert!(mt.1.columns[0][0]
            .items
            .iter()
            .any(|it| matches!(it, TitleInline::Thanks { marker, .. } if marker == "*")));
        assert!(mt.2.iter().any(|it| matches!(it, TitleInline::Math(_))));
    }
}
