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
                | "aamas"
                | "acm_proc_article-sp"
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
                | "mn2e"
                | "achemso"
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

    pub(in crate::vm) fn preview_tokens_without_thanks(&mut self, raw: &[Token]) -> String {
        let mut filtered = Vec::with_capacity(raw.len());
        let mut i = 0usize;
        while i < raw.len() {
            if let TokenKind::ControlSeq(cid) = raw[i].kind {
                let cname = self.interner.resolve(cid);
                if matches!(
                    cname,
                    "thanks" | "sthanks" | "titlenote" | "authornote" | "footnote"
                ) {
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
                if matches!(cname, "__ferritex_and_col" | "And" | "AND") {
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
        self.set_internal_str("__ftx_maketitle_used", "0", span);
        self.set_internal_str("__ftx_rvx_maketitle_done", "0", span);
        self.reset_acm_maketitle_flag(span);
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
        if force_append_sep.is_none()
            && self.is_revtex_class()
            && !self.in_local_pkg_or_cls()
            && !self.revtex_maketitle_done()
        {
            self.record_revtex_author(raw.clone(), span);
        } else if force_append_sep.is_none()
            && self.is_acmart_class()
            && !self.in_local_pkg_or_cls()
            && !self.acm_maketitle_done()
        {
            self.record_acm_author(raw.clone(), span);
        }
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
        if self.is_revtex_class()
            && !self.in_local_pkg_or_cls()
            && !self.revtex_maketitle_done()
        {
            self.record_revtex_affiliation(raw, span);
            return;
        }
        if self.is_acmart_class()
            && !self.in_local_pkg_or_cls()
            && !self.acm_maketitle_done()
        {
            self.record_acm_affiliation(raw, span);
            return;
        }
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
        suppress_marker: bool,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let idx = self
            .get_internal_str("__ftx_thanks_idx")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0)
            + 1;
        self.set_internal_str("__ftx_thanks_idx", &idx.to_string(), span);
        self.set_internal_toks(&format!("__ftx_thanks_body_{idx}"), body);
        let prefix = if suppress_marker {
            "\x01thanks_nomark:"
        } else {
            "\x01thanks:"
        };
        Some(StomachCommand::Footnote {
            marker: format!("{prefix}{idx}"),
            inline_superscript: true,
            text: String::new(),
            rich: Vec::new(),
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

    pub(in crate::vm) fn push_text_char_to_inlines(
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

    pub(in crate::vm) fn eval_tokens_to_inlines(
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
                    if ch == '\u{1F}' {
                        items.push(TitleInline::HSkip {
                            glue: GlueSpec::ZERO,
                            em_permille: 2000,
                        });
                        continue;
                    }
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
                    rich,
                    ..
                } => {
                    if let Some((idx_s, suppress_mark)) = marker
                        .strip_prefix("\x01thanks:")
                        .map(|s| (s, false))
                        .or_else(|| marker.strip_prefix("\x01thanks_nomark:").map(|s| (s, true)))
                    {
                        if let Ok(idx) = idx_s.parse::<usize>() {
                            let sym = if suppress_mark {
                                String::new()
                            } else {
                                Self::fnsymbol_marker(idx)
                            };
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
                    } else if inline_superscript && (!rich.is_empty() || !text.trim().is_empty()) {
                        let fn_items = if !rich.is_empty() {
                            rich
                        } else {
                            Self::plain_str_to_inlines(text.trim())
                        };
                        items.push(TitleInline::Thanks {
                            marker,
                            items: fn_items,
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

    pub(in crate::vm) fn inlines_to_plain_string(items: &[TitleInline]) -> String {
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

        let cls_kind = self.conf_cls_kind();
        let is_ruled_conf_grid = matches!(cls_kind, 20 | 21 | 24 | 25);
        let is_speech_conf = matches!(cls_kind, 22 | 23);

        self.open_group();
        let roman_fk = FontKey::styled(FontStyle::Roman, author_size);
        let italic_fk = FontKey::styled(FontStyle::Italic, author_size);
        let bold_fk = FontKey::styled(FontStyle::Bold, author_size);
        let start_col_fk = if is_ruled_conf_grid {
            bold_fk
        } else if is_speech_conf {
            italic_fk
        } else {
            roman_fk
        };
        if cls_kind == 24 {
            // `acl2016.sty`: `\def\and{\unskip\enspace{\rm and}\enspace}` (same-line shared affiliation!).
            let ig_cs = self.interner.intern("ignorespaces");
            self.bind_conf_zero_arg_macro(
                "and",
                vec![
                    Token::new(
                        TokenKind::Char {
                            ch: '\u{1A}',
                            cat: CatCode::Other,
                        },
                        span,
                    ),
                    Token::new(TokenKind::ControlSeq(ig_cs), span),
                ],
                false,
            );
        }
        self.eqtb.set_font(start_col_fk, false);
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
                    if ch == '\u{1A}' {
                        while matches!(cur_items.last(), Some(TitleInline::Space { .. })) {
                            cur_items.pop();
                        }
                        cur_items.push(TitleInline::HSkip {
                            glue: GlueSpec::ZERO,
                            em_permille: 500,
                        });
                        cur_items.push(TitleInline::Text {
                            text: String::from("and"),
                            style: RichStyleKind::Roman,
                            scale_permille: 1000,
                            color_rgba: None,
                        });
                        cur_items.push(TitleInline::HSkip {
                            glue: GlueSpec::ZERO,
                            em_permille: 500,
                        });
                        continue;
                    }
                    if ch == '\u{1C}' {
                        flush_row(&mut columns, &mut cur_items, cur_is_affil);
                        if !columns.last().unwrap().is_empty() {
                            columns.push(Vec::new());
                        }
                        columns.last_mut().unwrap().push(AuthorRow {
                            items: Vec::new(),
                            is_affiliation: false,
                            plain_text: String::from("\x1C"),
                        });
                        columns.push(Vec::new());
                        cur_is_affil = false;
                        self.eqtb.set_font(start_col_fk, false);
                        continue;
                    }
                    if ch == '\u{1D}' {
                        flush_row(&mut columns, &mut cur_items, cur_is_affil);
                        cur_is_affil = false;
                        self.eqtb.set_font(start_col_fk, false);
                        continue;
                    }
                    if ch == '\u{1E}' {
                        flush_row(&mut columns, &mut cur_items, cur_is_affil);
                        cur_is_affil = true;
                        self.eqtb.set_font(
                            if is_speech_conf { roman_fk } else { italic_fk },
                            false,
                        );
                        continue;
                    }
                    if ch == '\u{1F}' {
                        flush_row(&mut columns, &mut cur_items, cur_is_affil);
                        if !columns.last().unwrap().is_empty() {
                            columns.push(Vec::new());
                        }
                        cur_is_affil = false;
                        self.eqtb.set_font(start_col_fk, false);
                        continue;
                    }
                    let default_it = cur_is_affil && !is_speech_conf && !is_ruled_conf_grid;
                    let (st, sc) = self.classify_rich_font(font, default_it, author_size);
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
                    if is_ruled_conf_grid && !cur_is_affil {
                        self.eqtb.set_font(roman_fk, false);
                    }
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
                    rich,
                    ..
                } => {
                    if let Some((idx_s, suppress_mark)) = marker
                        .strip_prefix("\x01thanks:")
                        .map(|s| (s, false))
                        .or_else(|| marker.strip_prefix("\x01thanks_nomark:").map(|s| (s, true)))
                    {
                        if let Ok(idx) = idx_s.parse::<usize>() {
                            let sym = if suppress_mark {
                                String::new()
                            } else {
                                Self::fnsymbol_marker(idx)
                            };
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
                    } else if inline_superscript && (!rich.is_empty() || !text.trim().is_empty()) {
                        let fn_items = if !rich.is_empty() {
                            rich
                        } else {
                            Self::plain_str_to_inlines(text.trim())
                        };
                        cur_items.push(TitleInline::Thanks {
                            marker,
                            items: fn_items,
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

    // =========================================================================
    // Goal 3: REVTeX (`revtex4`, `revtex4-1`, `revtex4-2`) front matter & abstract
    // =========================================================================

    pub(in crate::vm) fn is_revtex_class(&self) -> bool {
        (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & 0xFF) == 2
    }

    pub(in crate::vm) fn revtex_maketitle_done(&mut self) -> bool {
        self.get_internal_str("__ftx_rvx_maketitle_done")
            .is_some_and(|v| v == "1")
    }

    fn revtex_address_mode(&mut self) -> (bool, bool) {
        // Returns `(use_superscript, merge_same_affil_groups)`.
        // APS default (`aps4-1.rtx`): `groupedaddress` `(false, true)`.
        // AIP default (`aip4-1.rtx`): `superscriptaddress` `(true, true)`.
        let mut sup = false;
        let mut merge_groups = true;
        if let Some(opts) = self.get_internal_str("__ftx_class_opts") {
            for raw_opt in opts.split(',') {
                match raw_opt.trim() {
                    "superscriptaddress" | "aip" => {
                        sup = true;
                        merge_groups = true;
                    }
                    "groupedaddress" | "runinaddress" => {
                        sup = false;
                        merge_groups = true;
                    }
                    "unsortedaddress" => {
                        sup = false;
                        merge_groups = false;
                    }
                    _ => {}
                }
            }
        }
        (sup, merge_groups)
    }

    pub(in crate::vm) fn get_internal_usize(&mut self, key: &str) -> usize {
        self.get_internal_str(key)
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(0)
    }

    fn normalize_affil_key(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        let mut prev_space = true;
        for ch in s.chars() {
            if ch.is_whitespace() {
                if !prev_space {
                    out.push(' ');
                    prev_space = true;
                }
            } else {
                out.push(ch);
                prev_space = false;
            }
        }
        if out.ends_with(' ') {
            out.pop();
        }
        out
    }

    pub(in crate::vm) fn url_str_to_roman_tokens(&mut self, s: &str, span: SourceSpan) -> Vec<Token> {
        let us_cs = self.interner.intern("_");
        let mut out = Vec::with_capacity(s.len());
        for ch in s.chars() {
            if ch == '_' {
                out.push(Token::new(TokenKind::ControlSeq(us_cs), span));
            } else if ch == ' ' {
                out.push(Token::new(
                    TokenKind::Char {
                        ch: ' ',
                        cat: CatCode::Space,
                    },
                    span,
                ));
            } else {
                out.push(Token::new(
                    TokenKind::Char {
                        ch,
                        cat: CatCode::Other,
                    },
                    span,
                ));
            }
        }
        out
    }

    fn record_revtex_author(&mut self, raw: Vec<Token>, span: SourceSpan) {
        let n = self.get_internal_usize("__ftx_rvx_n");
        if self
            .get_internal_str("__ftx_rvx_open_has_aff")
            .is_some_and(|v| v == "1")
        {
            self.set_internal_str("__ftx_rvx_open_start", &n.to_string(), span);
            self.set_internal_str("__ftx_rvx_open_has_aff", "0", span);
        }
        self.set_internal_str(&format!("__ftx_rvx_kind_{n}"), "au", span);
        self.set_internal_toks(&format!("__ftx_rvx_toks_{n}"), raw);
        self.set_internal_toks(&format!("__ftx_rvx_notes_{n}"), Vec::new());
        self.set_internal_str(&format!("__ftx_rvx_affs_{n}"), "", span);
        self.set_internal_str("__ftx_rvx_last_au", &n.to_string(), span);
        self.set_internal_str("__ftx_rvx_n", &(n + 1).to_string(), span);
    }

    pub(in crate::vm) fn record_collaboration_tokens(&mut self, raw: Vec<Token>, span: SourceSpan) {
        if self.in_local_pkg_or_cls() {
            return;
        }
        if self.is_revtex_class() && !self.revtex_maketitle_done() {
            let n = self.get_internal_usize("__ftx_rvx_n");
            // `\collaboration` finishes any preceding author group and starts its own entry.
            self.set_internal_str("__ftx_rvx_open_start", &n.to_string(), span);
            self.set_internal_str("__ftx_rvx_open_has_aff", "0", span);
            self.set_internal_str(&format!("__ftx_rvx_kind_{n}"), "co", span);
            self.set_internal_toks(&format!("__ftx_rvx_toks_{n}"), raw);
            self.set_internal_toks(&format!("__ftx_rvx_notes_{n}"), Vec::new());
            self.set_internal_str(&format!("__ftx_rvx_affs_{n}"), "", span);
            self.set_internal_str("__ftx_rvx_last_au", &n.to_string(), span);
            self.set_internal_str("__ftx_rvx_n", &(n + 1).to_string(), span);
            return;
        }
        let preview = self.preview_tokens_without_thanks(&raw);
        let trimmed = preview.trim();
        if !trimmed.is_empty() {
            let mut wrapped = Self::str_to_other_tokens("(", span);
            wrapped.extend(raw);
            wrapped.extend(Self::str_to_other_tokens(")", span));
            self.set_or_append_author_tokens(None, wrapped, Some(" \\\\ "), span);
        }
    }

    pub(in crate::vm) fn record_revtex_noaffiliation(&mut self, span: SourceSpan) {
        if !self.is_revtex_class() || self.in_local_pkg_or_cls() || self.revtex_maketitle_done() {
            return;
        }
        let n = self.get_internal_usize("__ftx_rvx_n");
        self.set_internal_str("__ftx_rvx_open_start", &n.to_string(), span);
        self.set_internal_str("__ftx_rvx_open_has_aff", "0", span);
    }

    fn record_revtex_affiliation(&mut self, raw: Vec<Token>, span: SourceSpan) {
        let preview = self.preview_tokens_without_thanks(&raw);
        let norm_key = Self::normalize_affil_key(&preview);
        if norm_key.is_empty() {
            return;
        }
        let (_, merge_groups) = self.revtex_address_mode();
        let aff_n = self.get_internal_usize("__ftx_rvx_aff_n");
        let mut found_idx = None;
        if merge_groups {
            for idx in 1..=aff_n {
                if self
                    .get_internal_str(&format!("__ftx_rvx_aff_key_{idx}"))
                    .is_some_and(|k| k == norm_key)
                {
                    found_idx = Some(idx);
                    break;
                }
            }
        }
        let aff_idx = match found_idx {
            Some(idx) => idx,
            None => {
                let next_idx = aff_n + 1;
                self.set_internal_str(&format!("__ftx_rvx_aff_key_{next_idx}"), &norm_key, span);
                self.set_internal_toks(&format!("__ftx_rvx_aff_toks_{next_idx}"), raw);
                self.set_internal_str("__ftx_rvx_aff_n", &next_idx.to_string(), span);
                next_idx
            }
        };

        let n = self.get_internal_usize("__ftx_rvx_n");
        let open_start = self.get_internal_usize("__ftx_rvx_open_start").min(n);
        let aff_s = aff_idx.to_string();
        for k in open_start..n {
            let key = format!("__ftx_rvx_affs_{k}");
            let cur = self.get_internal_str(&key).unwrap_or_default();
            let already = cur.split(',').any(|p| p.trim() == aff_s);
            if !already {
                let next_csv = if cur.trim().is_empty() {
                    aff_s.clone()
                } else {
                    format!("{cur},{aff_s}")
                };
                self.set_internal_str(&key, &next_csv, span);
            }
        }
        self.set_internal_str("__ftx_rvx_open_has_aff", "1", span);
    }

    pub(in crate::vm) fn append_revtex_author_note(
        &mut self,
        opt_toks: Option<Vec<Token>>,
        body: Vec<Token>,
        span: SourceSpan,
    ) {
        let mut combined = Vec::new();
        if let Some(opt) = opt_toks {
            combined.extend(opt);
        }
        combined.extend(body);
        if combined.is_empty() {
            return;
        }
        if let Some(last_s) = self.get_internal_str("__ftx_rvx_last_au") {
            if let Ok(k) = last_s.trim().parse::<usize>() {
                let n = self.get_internal_usize("__ftx_rvx_n");
                if k < n {
                    let key = format!("__ftx_rvx_notes_{k}");
                    let mut cur = self.get_internal_toks(&key).unwrap_or_default();
                    if !cur.is_empty() {
                        cur.extend(Self::str_to_other_tokens(";", span));
                        cur.push(Token::new(
                            TokenKind::Char {
                                ch: ' ',
                                cat: CatCode::Space,
                            },
                            span,
                        ));
                    }
                    cur.extend(combined);
                    self.set_internal_toks(&key, cur);
                    return;
                }
            }
        }
        // Before any `\author`: `\title{...}\thanks{...}` attaches footnote to the title!
        if !self.title_text.is_empty() {
            let thanks_cs = self.interner.intern("thanks");
            let mut extra = vec![
                Token::new(TokenKind::ControlSeq(thanks_cs), span),
                Token::new(
                    TokenKind::Char {
                        ch: '{',
                        cat: CatCode::BeginGroup,
                    },
                    span,
                ),
            ];
            extra.extend(combined);
            extra.push(Token::new(
                TokenKind::Char {
                    ch: '}',
                    cat: CatCode::EndGroup,
                },
                span,
            ));
            self.append_internal_toks("__ftx_title_toks", &extra);
            let updated_sync = self.title_text.clone();
            self.set_internal_str("__ftx_title_sync", &updated_sync, span);
        }
    }

    pub(in crate::vm) fn is_before_begin_document(&self) -> bool {
        if self.in_document {
            return false;
        }
        // When `TexVm` is reconstructed from a mid-document `Checkpoint`, `self.in_document`
        // starts `false` even though the main source cursor is already past `\begin{document}`.
        if let Some(InputFrame::Source {
            file_id: FileId::MAIN,
            bytes,
            pos,
            ..
        }) = self.input_stack.first()
        {
            let prefix = &bytes[..(*pos).min(bytes.len())];
            return !prefix.windows(16).any(|w| w == b"\\begin{document}");
        }
        false
    }

    pub(in crate::vm) fn prim_maketitle(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        if let Some(res) = self.try_emit_science_maketitle(span) {
            return res;
        }
        if self
            .get_internal_str("__ftx_maketitle_used")
            .is_some_and(|v| v == "1")
        {
            return None;
        }
        if self.eqtb.count(CountReg::STANDARD_CLASS) != 0
            && self.eqtb.count(CountReg::COLUMN_COUNT) >= 2
            && self.interner.resolve(cs_id) == "maketitle"
        {
            // article.cls in two-column mode: \twocolumn[\@maketitle], the title block
            // set across the full text width above both columns.
            self.open_group();
            let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
            self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
            let inner = self.interner.intern("__ferritex_maketitle");
            let end_id = self.interner.intern("__ferritex_endspanhdr");
            self.push_tokens(vec![
                Token::new(TokenKind::ControlSeq(inner), span),
                Token::new(TokenKind::ControlSeq(end_id), span),
            ]);
            return Some(StomachCommand::SetColumns {
                columns: 2,
                spanning_header: true,
            });
        }
        Some(self.make_title_command(span))
    }

    pub(in crate::vm) fn defer_preamble_abstract(&mut self, span: SourceSpan) {
        let mut body: Vec<Token> = Vec::new();
        let mut depth = 1i32;
        let mut safety = 0usize;
        while depth > 0 && safety < 65_536 {
            safety += 1;
            let Some(tok) = self.next_raw_token() else {
                break;
            };
            if let TokenKind::ControlSeq(cid) = tok.kind {
                let cname = self.interner.resolve(cid);
                if cname == "begin" || cname == "end" {
                    let is_begin = cname == "begin";
                    let mut look = vec![tok];
                    while let Some(ws) = self.next_raw_token() {
                        let is_sp = matches!(ws.kind, TokenKind::Char { cat: CatCode::Space, .. });
                        look.push(ws);
                        if !is_sp {
                            break;
                        }
                    }
                    if look.last().is_some_and(|t| self.is_begin_group_token(t)) {
                        let mut env_name = String::new();
                        let mut grp_d = 1i32;
                        while grp_d > 0 {
                            let Some(nt) = self.next_raw_token() else {
                                break;
                            };
                            if self.is_begin_group_token(&nt) {
                                grp_d += 1;
                                look.push(nt);
                            } else if self.is_end_group_token(&nt) {
                                grp_d -= 1;
                                look.push(nt);
                            } else {
                                if grp_d == 1 {
                                    if let TokenKind::Char { ch, .. } = nt.kind {
                                        env_name.push(ch);
                                    }
                                }
                                look.push(nt);
                            }
                        }
                        if env_name.trim() == "abstract" {
                            if is_begin {
                                depth += 1;
                            } else {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                        }
                    }
                    body.extend(look);
                    continue;
                }
            }
            body.push(tok);
        }
        let mut wrapped = self.tokenize_tex_snippet("\\begin{abstract}", span);
        wrapped.extend(body);
        wrapped.extend(self.tokenize_tex_snippet("\\end{abstract}", span));
        self.at_begin_document_hooks.push(wrapped);
    }

    pub(in crate::vm) fn prepare_revtex_abstract_body(&mut self, span: SourceSpan) {
        // Consume leading whitespace and blank-line `\par` tokens right after `\begin{abstract}`
        // (e.g. `2010.14097` has a blank line before the first word of the abstract).
        let mut first_non_ws: Option<Token> = None;
        while let Some(tok) = self.next_raw_token() {
            let is_ws_or_par = matches!(tok.kind, TokenKind::Char { cat: CatCode::Space, .. })
                || tok.kind == TokenKind::ControlSeq(self.par_cs)
                || matches!(tok.kind, TokenKind::ControlSeq(cid) if self.interner.resolve(cid) == "par");
            if !is_ws_or_par {
                first_non_ws = Some(tok);
                break;
            }
        }
        let Some(first_tok) = first_non_ws else {
            return;
        };
        let is_immediate_end = matches!(
            first_tok.kind,
            TokenKind::ControlSeq(cid) if self.interner.resolve(cid) == "end"
        );
        self.push_tokens(vec![first_tok]);
        if is_immediate_end {
            return;
        }
        let preprint = (self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & (1 << 10)) != 0
            || self.eqtb.count(CountReg::CLASS_PT) == 12;
        let setup_snip = if preprint {
            String::from("\\baselineskip=18pt\\parindent=12pt\\kern12pt\\ignorespaces ")
        } else {
            // `aps4-1.rtx`: `\frontmatter@abstractwidth = 400pt`, `\small` (`9pt / 10.5pt`),
            // `\parindent = 1em` (`9.25pt`). `BeginAbstract` already applies `36pt` side margins.
            let full_tw = self
                .eqtb
                .dimen(DimenReg::FULL_TEXTWIDTH)
                .max(self.eqtb.dimen(DimenReg::HSIZE));
            let desired_side = Scaled::from_sp(
                ((full_tw - Scaled::from_pt_int(400)).sp() / 2).max(0),
            );
            let extra_sp = (desired_side - Scaled::from_pt_int(36)).sp().max(0);
            format!(
                "\\leftskip={extra_sp}sp\\rightskip={extra_sp}sp\\baselineskip=10.5pt\\parindent=9.25pt\\kern9.25pt\\ignorespaces "
            )
        };
        let setup_toks = self.tokenize_tex_snippet(&setup_snip, span);
        self.push_tokens(setup_toks);
    }

    fn clear_revtex_frontmatter_state(&mut self, span: SourceSpan) {
        self.set_internal_str("__ftx_rvx_n", "0", span);
        self.set_internal_str("__ftx_rvx_aff_n", "0", span);
        self.set_internal_str("__ftx_rvx_open_start", "0", span);
        self.set_internal_str("__ftx_rvx_open_has_aff", "0", span);
        self.set_internal_str("__ftx_rvx_last_au", "", span);
        self.set_internal_str("__ftx_rvx_maketitle_done", "1", span);
    }

    fn build_revtex_author_block(
        &mut self,
        author_size: Scaled,
        affil_size: Scaled,
        span: SourceSpan,
    ) -> (AuthorBlock, String) {
        #[derive(Clone)]
        struct RvxEntry {
            is_collab: bool,
            toks: Vec<Token>,
            notes: Vec<Token>,
            aff_ids: Vec<usize>,
        }

        let n = self.get_internal_usize("__ftx_rvx_n");
        let aff_n = self.get_internal_usize("__ftx_rvx_aff_n");
        let (use_superscript, merge_groups) = self.revtex_address_mode();

        let mut entries = Vec::with_capacity(n);
        for k in 0..n {
            let is_collab = self
                .get_internal_str(&format!("__ftx_rvx_kind_{k}"))
                .is_some_and(|s| s == "co");
            let toks = self
                .get_internal_toks(&format!("__ftx_rvx_toks_{k}"))
                .unwrap_or_default();
            let notes = self
                .get_internal_toks(&format!("__ftx_rvx_notes_{k}"))
                .unwrap_or_default();
            let aff_ids: Vec<usize> = self
                .get_internal_str(&format!("__ftx_rvx_affs_{k}"))
                .unwrap_or_default()
                .split(',')
                .filter_map(|p| p.trim().parse::<usize>().ok())
                .filter(|&id| id >= 1 && id <= aff_n)
                .collect();
            entries.push(RvxEntry {
                is_collab,
                toks,
                notes,
                aff_ids,
            });
        }

        let mut aff_toks_vec: Vec<Vec<Token>> = Vec::with_capacity(aff_n);
        for idx in 1..=aff_n {
            aff_toks_vec.push(
                self.get_internal_toks(&format!("__ftx_rvx_aff_toks_{idx}"))
                    .unwrap_or_default(),
            );
        }

        let fn_pt = Scaled::from_pt_f64((self.base_font_pt - 2.0).max(8.0));
        let mut dedup_notes: Vec<(String, String)> = Vec::new();

        let mut eval_note = |vm: &mut Self, note_toks: Vec<Token>| -> Option<(String, Vec<TitleInline>)> {
            if note_toks.is_empty() {
                return None;
            }
            let note_inlines = vm.eval_tokens_to_inlines(note_toks, fn_pt, false, span);
            let note_plain = Self::normalize_affil_key(&Self::inlines_to_plain_string(&note_inlines));
            if note_plain.is_empty() && note_inlines.is_empty() {
                return None;
            }
            if let Some((_, existing_sym)) = dedup_notes.iter().find(|(p, _)| *p == note_plain) {
                return Some((existing_sym.clone(), Vec::new()));
            }
            let idx = vm.get_internal_usize("__ftx_thanks_idx") + 1;
            vm.set_internal_str("__ftx_thanks_idx", &idx.to_string(), span);
            let sym = Self::fnsymbol_marker(idx);
            dedup_notes.push((note_plain, sym.clone()));
            Some((sym, note_inlines))
        };

        let format_author_group = |vm: &mut Self,
                                   aus: &[RvxEntry],
                                   show_aff_nums: bool,
                                   eval_note_fn: &mut dyn FnMut(&mut Self, Vec<Token>) -> Option<(String, Vec<TitleInline>)>|
         -> Option<AuthorRow> {
            let mut rendered_aus: Vec<(Vec<TitleInline>, Vec<usize>, Option<(String, Vec<TitleInline>)>)> =
                Vec::new();
            for au in aus {
                let mut au_items =
                    vm.eval_tokens_to_inlines(au.toks.clone(), author_size, false, span);
                while matches!(au_items.first(), Some(TitleInline::Space { non_breaking: false })) {
                    au_items.remove(0);
                }
                while matches!(au_items.last(), Some(TitleInline::Space { non_breaking: false })) {
                    au_items.pop();
                }
                if au_items.is_empty() {
                    continue;
                }
                let note_opt = eval_note_fn(vm, au.notes.clone());
                rendered_aus.push((au_items, au.aff_ids.clone(), note_opt));
            }
            let k_len = rendered_aus.len();
            if k_len == 0 {
                return None;
            }
            let mut combined: Vec<TitleInline> = Vec::new();
            for (idx, (au_items, aff_ids, note_opt)) in rendered_aus.into_iter().enumerate() {
                combined.extend(au_items);
                // `revtex4-1.cls` `\doauthor`: comma precedes superscripts for `k_len >= 3` on all but last author.
                if k_len >= 3 && idx + 1 < k_len {
                    Self::push_text_char_to_inlines(
                        &mut combined,
                        ',',
                        RichStyleKind::Inherit,
                        1000,
                        None,
                    );
                }
                let eff_affs: &[usize] = if show_aff_nums { &aff_ids } else { &[] };
                match (!eff_affs.is_empty(), note_opt) {
                    (true, None) => {
                        let nums = eff_affs
                            .iter()
                            .map(usize::to_string)
                            .collect::<Vec<_>>()
                            .join(",\\,");
                        let sup_toks =
                            vm.tokenize_tex_snippet(&format!("$^{{\\mathrm{{{nums}}}}}$"), span);
                        combined.extend(vm.eval_tokens_to_inlines(
                            sup_toks,
                            author_size,
                            false,
                            span,
                        ));
                    }
                    (true, Some((sym, note_items))) => {
                        let nums = eff_affs
                            .iter()
                            .map(usize::to_string)
                            .collect::<Vec<_>>()
                            .join(",\\,");
                        let sup_toks = vm.tokenize_tex_snippet(
                            &format!("$^{{\\mathrm{{{nums},\\,}}}}$"),
                            span,
                        );
                        combined.extend(vm.eval_tokens_to_inlines(
                            sup_toks,
                            author_size,
                            false,
                            span,
                        ));
                        combined.push(TitleInline::Thanks {
                            marker: sym,
                            items: note_items,
                        });
                    }
                    (false, Some((sym, note_items))) => {
                        combined.push(TitleInline::Thanks {
                            marker: sym,
                            items: note_items,
                        });
                    }
                    (false, None) => {}
                }
                if idx + 1 < k_len {
                    combined.push(TitleInline::Space {
                        non_breaking: false,
                    });
                    if idx + 2 == k_len {
                        for ch in "and".chars() {
                            Self::push_text_char_to_inlines(
                                &mut combined,
                                ch,
                                RichStyleKind::Inherit,
                                1000,
                                None,
                            );
                        }
                        combined.push(TitleInline::Space {
                            non_breaking: false,
                        });
                    }
                }
            }
            let plain_text = Self::inlines_to_plain_string(&combined);
            Some(AuthorRow {
                items: combined,
                is_affiliation: false,
                plain_text,
            })
        };

        let format_collab = |vm: &mut Self,
                             co: &RvxEntry,
                             show_aff_nums: bool,
                             eval_note_fn: &mut dyn FnMut(&mut Self, Vec<Token>) -> Option<(String, Vec<TitleInline>)>|
         -> Option<AuthorRow> {
            let mut inner = vm.eval_tokens_to_inlines(co.toks.clone(), author_size, false, span);
            while matches!(inner.first(), Some(TitleInline::Space { non_breaking: false })) {
                inner.remove(0);
            }
            while matches!(inner.last(), Some(TitleInline::Space { non_breaking: false })) {
                inner.pop();
            }
            if inner.is_empty() {
                return None;
            }
            let raw_plain = Self::inlines_to_plain_string(&inner);
            let already_parens = raw_plain.starts_with('(') && raw_plain.ends_with(')');
            let mut items = Vec::with_capacity(inner.len() + 4);
            if !already_parens {
                Self::push_text_char_to_inlines(&mut items, '(', RichStyleKind::Inherit, 1000, None);
            }
            items.extend(inner);
            if !already_parens {
                Self::push_text_char_to_inlines(&mut items, ')', RichStyleKind::Inherit, 1000, None);
            }
            let eff_affs: &[usize] = if show_aff_nums { &co.aff_ids } else { &[] };
            if !eff_affs.is_empty() {
                let nums = eff_affs
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(",\\,");
                let sup_toks =
                    vm.tokenize_tex_snippet(&format!("$^{{\\mathrm{{{nums}}}}}$"), span);
                items.extend(vm.eval_tokens_to_inlines(sup_toks, author_size, false, span));
            }
            if let Some((sym, note_items)) = eval_note_fn(vm, co.notes.clone()) {
                items.push(TitleInline::Thanks {
                    marker: sym,
                    items: note_items,
                });
            }
            let plain_text = Self::inlines_to_plain_string(&items);
            Some(AuthorRow {
                items,
                is_affiliation: false,
                plain_text,
            })
        };

        let mut columns: Vec<Vec<AuthorRow>> = Vec::new();
        if use_superscript {
            let mut col_rows: Vec<AuthorRow> = Vec::new();
            let mut seg_aus: Vec<RvxEntry> = Vec::new();
            for entry in &entries {
                if entry.is_collab {
                    if !seg_aus.is_empty() {
                        if let Some(row) =
                            format_author_group(self, &seg_aus, true, &mut eval_note)
                        {
                            col_rows.push(row);
                        }
                        seg_aus.clear();
                    }
                    if let Some(co_row) = format_collab(self, entry, true, &mut eval_note) {
                        col_rows.push(co_row);
                    }
                } else {
                    seg_aus.push(entry.clone());
                }
            }
            if !seg_aus.is_empty() {
                if let Some(row) = format_author_group(self, &seg_aus, true, &mut eval_note) {
                    col_rows.push(row);
                }
            }
            for (i, aff_toks) in aff_toks_vec.into_iter().enumerate() {
                let aff_num = i + 1;
                let aff_body = self.eval_tokens_to_inlines(aff_toks, affil_size, true, span);
                if aff_body.is_empty() {
                    continue;
                }
                let mut row_items = Vec::with_capacity(aff_body.len() + 2);
                let sup_toks =
                    self.tokenize_tex_snippet(&format!("$^{{\\mathrm{{{aff_num}}}}}$"), span);
                row_items.extend(self.eval_tokens_to_inlines(sup_toks, affil_size, false, span));
                row_items.extend(aff_body);
                let plain_text = format!("{aff_num} {}", Self::inlines_to_plain_string(&row_items));
                col_rows.push(AuthorRow {
                    items: row_items,
                    is_affiliation: true,
                    plain_text,
                });
            }
            if !col_rows.is_empty() {
                columns.push(col_rows);
            }
        } else {
            // `groupedaddress` / `unsortedaddress`: group authors sharing the same affiliation set.
            let mut i = 0usize;
            while i < entries.len() {
                let mut seg_end = i;
                while seg_end < entries.len() && !entries[seg_end].is_collab {
                    seg_end += 1;
                }
                let slice = &entries[i..seg_end];
                let mut groups: Vec<(Vec<usize>, Vec<RvxEntry>)> = Vec::new();
                for au in slice {
                    if merge_groups {
                        if let Some((_, list)) =
                            groups.iter_mut().find(|(affs, _)| *affs == au.aff_ids)
                        {
                            list.push(au.clone());
                            continue;
                        }
                    } else if let Some((last_affs, list)) = groups.last_mut() {
                        if *last_affs == au.aff_ids {
                            list.push(au.clone());
                            continue;
                        }
                    }
                    groups.push((au.aff_ids.clone(), vec![au.clone()]));
                }
                for (aff_ids, group_aus) in groups {
                    let mut group_rows = Vec::new();
                    if let Some(au_row) =
                        format_author_group(self, &group_aus, false, &mut eval_note)
                    {
                        group_rows.push(au_row);
                    }
                    for &aid in &aff_ids {
                        if let Some(aff_toks) = aff_toks_vec.get(aid - 1) {
                            let aff_items = self.eval_tokens_to_inlines(
                                aff_toks.clone(),
                                affil_size,
                                true,
                                span,
                            );
                            if !aff_items.is_empty() {
                                let plain_text = Self::inlines_to_plain_string(&aff_items);
                                group_rows.push(AuthorRow {
                                    items: aff_items,
                                    is_affiliation: true,
                                    plain_text,
                                });
                            }
                        }
                    }
                    if !group_rows.is_empty() {
                        columns.push(group_rows);
                    }
                }
                while seg_end < entries.len() && entries[seg_end].is_collab {
                    if let Some(co_row) =
                        format_collab(self, &entries[seg_end], false, &mut eval_note)
                    {
                        if let Some(last_col) = columns.last_mut() {
                            last_col.push(co_row);
                        } else {
                            columns.push(vec![co_row]);
                        }
                    }
                    seg_end += 1;
                }
                i = seg_end;
            }
        }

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

    /// Build `StomachCommand::MakeTitle` with pre-evaluated rich title, author, and date content.
    pub(in crate::vm) fn make_title_command(&mut self, span: SourceSpan) -> StomachCommand {
        if self.is_acmart_class() {
            return self.build_acmart_maketitle_command(span);
        }
        let class_pt = self.eqtb.count(CountReg::CLASS_PT);
        let cls_flags = self.eqtb.count(super::classes::LAYOUT_CLASS_REG);
        let cls_kind = cls_flags & 0xFF;
        let is_sigalt = self.is_sig_alternate_class();
        let revtex_preprint = (cls_flags & (1 << 10)) != 0 || class_pt == 12;
        let conf_pts = Self::conf_style_title_author_pt(cls_kind, class_pt);
        let title_pt = if let Some((tp, _)) = conf_pts {
            tp
        } else {
            match cls_kind {
                1 => 24.0,
                2 => {
                    if revtex_preprint {
                        14.4
                    } else {
                        12.0
                    }
                }
                3 if is_sigalt => 18.0,
                5 => match class_pt {
                    11 => 11.0,
                    12 => 12.0,
                    _ => 10.0,
                },
                6 => 14.4,
                _ => latex_size_pt(class_pt, LatexSize::Large3).0,
            }
        };
        let author_pt = if let Some((_, ap)) = conf_pts {
            ap
        } else {
            match cls_kind {
                1 => 11.0,
                2 => {
                    if revtex_preprint {
                        12.0
                    } else {
                        10.0
                    }
                }
                3 if is_sigalt => 12.0,
                5 => 8.0,
                6 => 10.0,
                _ => latex_size_pt(class_pt, LatexSize::Large).0,
            }
        };
        let date_pt = if cls_kind == 2 {
            if revtex_preprint { 10.95 } else { 9.0 }
        } else if cls_kind == 21 {
            10.0
        } else {
            latex_size_pt(class_pt, LatexSize::Large).0
        };

        if cls_kind == 24 {
            if let Some(tb_sp) = self.lookup_acl_titlebox_sp() {
                let half_pt = (((tb_sp as f64) / 65536.0) * 2.0).round().clamp(1.0, 511.0) as i32;
                let cur = self.eqtb.count(super::classes::LAYOUT_CLASS_REG) & !(0x1FF << 22);
                self.eqtb.set_count(super::classes::LAYOUT_CLASS_REG, cur | (half_pt << 22), true);
            }
        }

        self.set_internal_str("__ftx_in_maketitle_eval", "1", span);
        self.set_internal_str("__ftx_thanks_idx", "0", span);

        let title_synced = self
            .get_internal_str("__ftx_title_sync")
            .is_some_and(|s| s == self.title_text);
        let raw_rich_title = if title_synced {
            let toks = self.get_internal_toks("__ftx_title_toks").unwrap_or_default();
            self.eval_tokens_to_inlines(toks, Scaled::from_pt_f64(title_pt), false, span)
        } else {
            Self::plain_str_to_inlines(self.title_text.trim())
        };
        let rich_title = if cls_kind == 21 {
            super::conf_styles::to_small_caps_inlines(&raw_rich_title)
        } else {
            raw_rich_title
        };

        let author_synced = self
            .get_internal_str("__ftx_author_sync")
            .is_some_and(|s| s == self.author_text);
        let (mut rich_author, evaluated_author_str) =
            if cls_kind == 2 && self.get_internal_usize("__ftx_rvx_n") > 0 {
                let affil_pt = if revtex_preprint { 10.95 } else { 9.0 };
                self.build_revtex_author_block(
                    Scaled::from_pt_f64(author_pt),
                    Scaled::from_pt_f64(affil_pt),
                    span,
                )
            } else if author_synced {
                let toks = self.get_internal_toks("__ftx_author_toks").unwrap_or_default();
                self.eval_tokens_to_author_block(toks, Scaled::from_pt_f64(author_pt), span)
            } else {
                (
                    Self::plain_author_to_block(&self.author_text),
                    self.author_text.clone(),
                )
            };
        if matches!(cls_kind, 22 | 23) {
            if let Some(email) = self.get_internal_str("__ftx_conf_email") {
                let em_trim = email.trim();
                if !em_trim.is_empty() {
                    let row = AuthorRow {
                        items: vec![TitleInline::Text {
                            text: em_trim.to_string(),
                            style: RichStyleKind::Typewriter,
                            scale_permille: 750,
                            color_rgba: None,
                        }],
                        is_affiliation: true,
                        plain_text: format!("\x1B{em_trim}"),
                    };
                    if let Some(last_col) = rich_author.columns.last_mut() {
                        last_col.push(row);
                    } else {
                        rich_author.columns.push(vec![row]);
                    }
                }
            }
        }
        if !evaluated_author_str.is_empty() {
            self.author_text = evaluated_author_str.clone();
            self.set_internal_str("__ftx_author_sync", &evaluated_author_str, span);
        }

        let date_synced = self
            .get_internal_str("__ftx_date_sync")
            .is_some_and(|s| s == self.date_text);
        let (eff_date_str, rich_date) = if date_synced {
            let toks = self.get_internal_toks("__ftx_date_toks").unwrap_or_default();
            (
                self.date_text.clone(),
                self.eval_tokens_to_inlines(toks, Scaled::from_pt_f64(date_pt), false, span),
            )
        } else if cls_kind == 21 && self.date_text.trim().is_empty() {
            let td = self.job_date.latex_today();
            let inlines = Self::plain_str_to_inlines(&td);
            (td, inlines)
        } else {
            (
                self.date_text.clone(),
                Self::plain_str_to_inlines(self.date_text.trim()),
            )
        };

        self.set_internal_str("__ftx_in_maketitle_eval", "0", span);
        if cls_kind == 21 && self.eqtb.toks(ToksReg::ARXIV_RUNNING_HEADER).is_none() {
            let t_clean: String = self
                .title_text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let hdr_s = if !t_clean.is_empty() && !eff_date_str.trim().is_empty() {
                format!("{t_clean} - {}", eff_date_str.trim())
            } else {
                t_clean
            };
            if !hdr_s.is_empty() {
                let toks = Self::str_to_other_tokens(&hdr_s, span);
                self.eqtb
                    .set_toks(ToksReg::ARXIV_RUNNING_HEADER, Some(std::sync::Arc::new(toks)), true);
            }
        }
        if is_sigalt {
            self.attach_sig_alternate_copyright_footnote(&mut rich_author, span);
            self.set_internal_str("__ftx_acm_maketitle_done", "1", span);
        }
        if cls_kind == 2 {
            self.clear_revtex_frontmatter_state(span);
        }
        if !self.is_before_begin_document() && !self.in_local_pkg_or_cls() {
            // LaTeX (`article.cls`, `revtex4-1.cls` `\frontmatter@maketitle`): `\global\let\maketitle\relax`
            // so redundant `\maketitle` calls (e.g. `1804.10294`) do not duplicate the title block.
            self.set_internal_str("__ftx_maketitle_used", "1", span);
        }

        StomachCommand::MakeTitle {
            title: self.title_text.clone(),
            author: self.author_text.clone(),
            date: eff_date_str,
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

    #[test]
    fn revtex_deduplicates_superscript_affiliations_collaboration_email_and_redundant_maketitle() {
        let vfs = MemoryVfs::new();
        let src = br#"\documentclass[reprint,aps,prd,superscriptaddress]{revtex4-1}
\begin{document}
\author{R.~Acciarri}\affiliation{Fermi National Accelerator Lab}
\author{C.~Adams}\affiliation{Yale University}
\author{F.~Cavanna}\affiliation{Fermi National Accelerator Lab}\affiliation{Yale University}
\author{T.~Yang}\email{tj_yang@fnal.gov}\affiliation{Fermi National Accelerator Lab}
\author{G.P.~Zeller}\affiliation{Fermi National Accelerator Lab}
\collaboration{The ArgoNeuT Collaboration}\noaffiliation
\begin{abstract}
We report on the first cross section measurement on argon.
\end{abstract}
\title{First measurement of $\nu_\mu$ pion production}
\date{December 3, 2026}
\maketitle
\maketitle
\section{Introduction}
Body text.
\end{document}
"#;
        let (_, cmds, diags) = run_vm_doc(&vfs, src);
        let errors: Vec<_> = diags.iter().filter(|d| d.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "unexpected errors: {errors:?}");

        let maketitles: Vec<_> = cmds
            .iter()
            .filter_map(|c| match c {
                StomachCommand::MakeTitle { rich_author, .. } => Some(rich_author),
                _ => None,
            })
            .collect();
        // Second `\maketitle` must be suppressed (`\let\maketitle\relax`).
        assert_eq!(maketitles.len(), 1, "expected exactly 1 MakeTitle command");

        let rows = &maketitles[0].columns[0];
        // Row 0: joined superscripted authors; Row 1: `(The ArgoNeuT Collaboration)`;
        // Rows 2..=3: exactly 2 deduplicated affiliations (`Fermi...` and `Yale...`).
        assert_eq!(rows.len(), 4, "unexpected rows: {rows:?}");
        assert!(!rows[0].is_affiliation);
        assert!(rows[0].plain_text.contains("Acciarri,"));
        assert!(rows[0].plain_text.contains("and G.P. Zeller"));
        assert!(rows[0]
            .items
            .iter()
            .any(|it| matches!(it, TitleInline::Thanks { marker, .. } if marker == "*")));
        assert!(!rows[1].is_affiliation);
        assert_eq!(rows[1].plain_text, "(The ArgoNeuT Collaboration)");
        assert!(rows[2].is_affiliation);
        assert!(rows[2].plain_text.contains("Fermi National Accelerator Lab"));
        assert!(rows[3].is_affiliation);
        assert!(rows[3].plain_text.contains("Yale University"));
    }
}
