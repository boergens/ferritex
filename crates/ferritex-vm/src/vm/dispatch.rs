//! `dispatch_primitive`: the non-expandable command of every primitive and native LaTeX command.

use super::*;

impl<'a> TexVm<'a> {
    pub(in crate::vm) fn dispatch_primitive(
        &mut self,
        prim: PrimId,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        self.scan_status.cur_cs = Some(cs_id);
        match prim {
            PrimId::Par => {
                self.in_hmode_hint = false;
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::EndParagraph {
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Long => {
                self.pending_long = true;
                None
            }
            PrimId::Outer => {
                self.pending_outer = true;
                None
            }
            PrimId::Protected => {
                self.pending_protected = true;
                None
            }
            PrimId::Global => {
                self.pending_global = true;
                None
            }
            PrimId::Immediate => {
                // §1375: \immediate\write writes now; \openout/\closeout are immediate here.
                let tok = self.next_expanded_token()?;
                if let TokenKind::ControlSeq(id) = tok.kind {
                    if matches!(self.eqtb.cs(id), CsBinding::Primitive(p) if p == PrimId::Write as u16) {
                        return self.prim_write(true);
                    }
                }
                self.back_input(tok);
                None
            }
            PrimId::Def => {
                self.handle_def(false, false);
                None
            }
            PrimId::Gdef => {
                self.handle_def(true, false);
                None
            }
            PrimId::Edef => {
                self.handle_def(false, true);
                None
            }
            PrimId::Xdef => {
                self.handle_def(true, true);
                None
            }
            PrimId::NewCommand => {
                self.handle_newcommand(0);
                None
            }
            PrimId::RenewCommand => {
                self.handle_newcommand(1);
                None
            }
            PrimId::ProvideCommand => {
                self.handle_newcommand(2);
                None
            }
            PrimId::Let => self.prim_let(),
            PrimId::FutureLet => {
                // tex.web §1221: `get_r_token` (skipping spaces), then two tokens that are put
                // back; the control sequence gets the meaning of the second one.
                let global = self.take_global_flag();
                let lhs = loop {
                    match self.next_raw_token() {
                        Some(t) if matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. }) => {
                        }
                        Some(t) => break t,
                        None => return None,
                    }
                };
                let Some(mid_tok) = self.next_raw_token() else {
                    return None;
                };
                let peek_opt = self.next_raw_token();
                if let (Some(target_id), Some(peek_tok)) =
                    (self.token_to_definable_cs(lhs), peek_opt)
                {
                    self.assign_let_target(target_id, peek_tok, global);
                    self.push_tokens(vec![mid_tok, peek_tok]);
                    // §1269: the `\afterassignment` token comes before the two tokens.
                    self.flush_after_assignment();
                } else {
                    self.back_input(mid_tok);
                }
                None
            }
            PrimId::AfterAssignment => {
                self.after_assignment = self.next_raw_token();
                None
            }
            PrimId::AfterGroup => {
                if let Some(tok) = self.next_raw_token() {
                    self.eqtb.push_aftergroup(tok);
                }
                None
            }
            PrimId::CharDef
            | PrimId::MathCharDef
            | PrimId::CountDef
            | PrimId::DimenDef
            | PrimId::SkipDef
            | PrimId::MuskipDef
            | PrimId::ToksDef => self.prim_char_def(prim),
            PrimId::Catcode
            | PrimId::Mathcode
            | PrimId::Delcode
            | PrimId::Sfcode
            | PrimId::Lccode
            | PrimId::Uccode => self.prim_catcode(prim, span),
            PrimId::LpCode | PrimId::RpCode | PrimId::EfCode => {
                let global = self.take_global_flag();
                let _fk = self.read_font_ident();
                let ch_idx = self.read_integer().clamp(0, 255) as usize;
                self.consume_optional_equals();
                let val = self.read_integer();
                let tbl = match prim {
                    PrimId::LpCode => MicrotypeTable::LpCode,
                    PrimId::RpCode => MicrotypeTable::RpCode,
                    _ => MicrotypeTable::EfCode,
                };
                self.eqtb.set_microtype_code(tbl, ch_idx, val, global);
                self.flush_after_assignment();
                None
            }
            PrimId::PdfFontExpand => {
                let global = self.take_global_flag();
                let _fk = self.read_font_ident();
                let stretch = self.read_integer().clamp(0, 500);
                let shrink = self.read_integer().clamp(0, 500);
                let step = self.read_integer().clamp(1, 100);
                let _ = self.try_consume_keyword("autoexpand");
                self.eqtb
                    .set_count(CountReg::FONT_EXPAND_STRETCH, stretch, global);
                self.eqtb
                    .set_count(CountReg::FONT_EXPAND_SHRINK, shrink, global);
                self.eqtb
                    .set_count(CountReg::FONT_EXPAND_STEP, step, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Uppercase | PrimId::Lowercase => {
                let table = if prim == PrimId::Uppercase {
                    CodeTable::UcCode
                } else {
                    CodeTable::LcCode
                };
                let mut grp = self.scan_general_text(); // §1288 scan_toks(false, false)
                for tok in &mut grp {
                    if let TokenKind::Char { ch, cat } = tok.kind {
                        if (ch as u32) < 256 {
                            let mapped = self.eqtb.code(table, ch as usize);
                            if (1..=255).contains(&mapped) {
                                tok.kind = TokenKind::Char {
                                    ch: (mapped as u8) as char,
                                    cat,
                                };
                            }
                        }
                    }
                }
                self.push_tokens(grp);
                None
            }
            PrimId::Font => self.prim_font(),
            PrimId::SkewChar => {
                let _ = self.take_global_flag();
                let fk = self.read_font_ident();
                self.consume_optional_equals();
                let sk = self.read_integer();
                self.fonts.set_skewchar(fk.tfm_id, sk);
                self.flush_after_assignment();
                None
            }
            // §1253: font assignments are always global.
            PrimId::HyphenChar => {
                let _ = self.take_global_flag();
                let fk = self.read_font_ident();
                self.consume_optional_equals();
                let hc = self.read_integer();
                self.fonts.set_hyphenchar(fk.tfm_id, hc);
                self.flush_after_assignment();
                None
            }
            PrimId::FontDimen => {
                let _ = self.take_global_flag();
                let param = self.read_integer();
                let fk = self.read_font_ident();
                self.consume_optional_equals();
                let val = self.read_stream_dimen();
                if let Err(k) = self.fonts.set_font_dimen(fk.tfm_id, param.max(0) as usize, val) {
                    self.font_dimen_error(fk, k, span);
                }
                self.flush_after_assignment();
                None
            }
            PrimId::TextFont | PrimId::ScriptFont | PrimId::ScriptScriptFont => {
                let global = self.take_global_flag();
                let tier = match prim {
                    PrimId::ScriptFont => 1,
                    PrimId::ScriptScriptFont => 2,
                    _ => 0,
                };
                let fam = self.read_integer().clamp(0, 15) as usize;
                self.consume_optional_equals();
                let fk = self.read_font_ident();
                self.eqtb.set_math_fam_font(tier, fam, fk.tfm_id, global);
                self.flush_after_assignment();
                None
            }
            PrimId::Relax | PrimId::NullFont | PrimId::NoexpandMarker => None,
            PrimId::IgnoreSpaces => {
                while let Some(tok) = self.next_expanded_token() {
                    if !matches!(
                        tok.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    ) {
                        self.back_input(tok);
                        break;
                    }
                }
                None
            }
            PrimId::BeginGroup => {
                self.open_group();
                None
            }
            PrimId::EndGroup => {
                self.close_group();
                None
            }
            PrimId::Vspace => {
                let star = self.consume_optional_star();
                let arg = self.read_braced_or_word_text();
                let glue = self.parse_glue_from_str(&arg);
                self.eqtb.set_skip(SkipReg::LAST_SKIP, glue, false);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue,
                    star,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Vskip => {
                let glue = self.read_stream_glue();
                self.in_hmode_hint = false;
                self.eqtb.set_skip(SkipReg::LAST_SKIP, glue, false);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue,
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::SmallSkip | PrimId::MedSkip | PrimId::BigSkip => {
                let pt = match prim {
                    PrimId::SmallSkip => 3.0,
                    PrimId::MedSkip => 6.0,
                    _ => 12.0,
                };
                let glue = GlueSpec::new(
                    Scaled::from_pt_f64(pt),
                    Scaled::from_pt_f64(pt / 3.0),
                    Scaled::from_pt_f64(pt / 3.0),
                );
                self.eqtb.set_skip(SkipReg::LAST_SKIP, glue, false);
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue,
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Vfil | PrimId::Vss => {
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: GlueSpec::hfil(),
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Vfill => {
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::VSkip {
                    glue: GlueSpec::hfill(),
                    star: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Unskip => {
                if self.in_hmode_hint {
                    Some(StomachCommand::Unskip)
                } else {
                    None
                }
            }
            PrimId::VfilNeg | PrimId::HfilNeg | PrimId::Unkern => None,
            PrimId::Hspace => {
                let star = self.consume_optional_star();
                if star {
                    let raw_arg = self.read_macro_arg();
                    let mut seq = self.tokenize_tex_snippet("\\penalty 10000\\hspace{", span);
                    seq.extend(raw_arg);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.in_hmode_hint = true;
                    self.push_tokens(seq);
                    Some(StomachCommand::InlineRule {
                        width: Scaled::ZERO,
                        height: Scaled::ZERO,
                        depth: Scaled::ZERO,
                        color_rgba: 0,
                        span,
                    })
                } else {
                    let arg = self.read_braced_or_word_text();
                    let glue = self.parse_glue_from_str(&arg);
                    self.in_hmode_hint = true;
                    Some(StomachCommand::HSkip { glue, span })
                }
            }
            PrimId::Hskip | PrimId::Mskip => {
                let glue = if prim == PrimId::Mskip {
                    // §1057 scan_glue(mu_val); §716 math_glue converts mu to sp
                    let g = self.scan_glue(Level::Mu);
                    let mut c = g;
                    c.width = Scaled(self.mu_to_sp(g.width.0));
                    if g.stretch_order == GlueOrder::Normal {
                        c.stretch = Scaled(self.mu_to_sp(g.stretch.0));
                    }
                    if g.shrink_order == GlueOrder::Normal {
                        c.shrink = Scaled(self.mu_to_sp(g.shrink.0));
                    }
                    c
                } else {
                    self.read_stream_glue()
                };
                self.in_hmode_hint = true;
                Some(StomachCommand::HSkip { glue, span })
            }
            PrimId::Kern | PrimId::Mkern => {
                let d = if prim == PrimId::Mkern {
                    // §1057 scan_dimen(mu); §717 math_kern converts mu to sp
                    let (w, _) = self.scan_dimen(true, false, None);
                    Scaled(self.mu_to_sp(w))
                } else {
                    self.read_stream_dimen()
                };
                if self.in_hmode_hint {
                    Some(StomachCommand::HKern { width: d })
                } else {
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    Some(StomachCommand::VSkip {
                        glue: GlueSpec::fixed(d),
                        star: true,
                        span,
                        safe_offset,
                        line,
                    })
                }
            }
            PrimId::Penalty => {
                let p = self.read_integer();
                if self.in_hmode_hint {
                    Some(StomachCommand::HPenalty { penalty: p })
                } else if p <= -10_000 && self.eqtb.count(CountReg::TEX_OUTPUT_ROUTINE) == 0 {
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    Some(StomachCommand::NewPage {
                        clear_page: false,
                        safe_offset,
                        line,
                    })
                } else {
                    let (safe_offset, line) = self.current_safe_main_cursor();
                    Some(StomachCommand::VPenalty {
                        penalty: p,
                        safe_offset,
                        line,
                    })
                }
            }
            PrimId::Hfil | PrimId::Hss => {
                self.in_hmode_hint = true;
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::hfil(),
                    span,
                })
            }
            PrimId::Hfill => {
                self.in_hmode_hint = true;
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::hfill(),
                    span,
                })
            }
            PrimId::Quad => {
                let q = self.fonts.em_quad(self.eqtb.font());
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::fixed(q),
                    span,
                })
            }
            PrimId::Qquad => {
                if self.bound_prim_name(cs_id) == "and" && self.in_maketitle_eval() {
                    return Some(StomachCommand::Char {
                        ch: '\u{1F}',
                        font: self.eqtb.font(),
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    });
                }
                let q = self.fonts.em_quad(self.eqtb.font());
                Some(StomachCommand::HSkip {
                    glue: GlueSpec::fixed(q + q),
                    span,
                })
            }
            PrimId::ThinSpace => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(1.6667)),
                span,
            }),
            PrimId::ItalicCorr => Some(StomachCommand::ItalicCorrection),
            PrimId::DiscHyphen => {
                self.in_hmode_hint = true;
                Some(StomachCommand::DiscretionaryHyphen {
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::MedSpace => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(2.2222)),
                span,
            }),
            PrimId::NegThinSpace => Some(StomachCommand::HSkip {
                glue: GlueSpec::fixed(Scaled::from_pt_f64(-1.6667)),
                span,
            }),
            PrimId::LineBreak => {
                let _ = self.consume_optional_star();
                let extra_vspace = if let Some(opt) = self.try_read_bracket_tokens() {
                    let txt = self.tokens_to_plain_text(&opt);
                    self.parse_dimen_from_str(&txt)
                } else {
                    Scaled::ZERO
                };
                Some(StomachCommand::ForceLineBreak { extra_vspace, span })
            }
            PrimId::NewPage => {
                self.in_hmode_hint = false;
                let (is_pb, clear_page) = {
                    let cname = self.interner.resolve(cs_id);
                    (cname == "pagebreak", cname == "clearpage")
                };
                if is_pb {
                    let _ = self.try_read_bracket_tokens();
                }
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::NewPage {
                    clear_page,
                    safe_offset,
                    line,
                })
            }
            PrimId::NoIndent => {
                self.in_hmode_hint = true;
                Some(StomachCommand::NoIndent)
            }
            PrimId::Indent => {
                if self.in_hmode_hint {
                    let pi = self.eqtb.dimen(DimenReg::PARINDENT).max(Scaled::ZERO);
                    Some(StomachCommand::InlineRule {
                        width: pi,
                        height: Scaled::ZERO,
                        depth: Scaled::ZERO,
                        color_rgba: 0,
                        span,
                    })
                } else {
                    self.in_hmode_hint = true;
                    None
                }
            }
            PrimId::Hrule | PrimId::Vrule => self.prim_hrule(prim, cs_id, span),
            PrimId::Leaders => {
                // Consume box or rule spec + glue (`\leaders\hrule\hfill`)
                let _ = self.next_expanded_token();
                let g = self.read_stream_glue();
                self.approximate(span, "\\leaders: leader rule/box dropped");
                Some(StomachCommand::HSkip { glue: g, span })
            }
            PrimId::SetBox => {
                // tex.web §1241: `\setbox<n>=<box>`; the box is built by the following
                // commands and assigned when its group ends (§1077).
                let global = self.take_global_flag();
                let idx = self.scan_register_num() as u16;
                self.consume_optional_equals();
                self.scan_box(BoxContext::SetBox { reg: idx, global }, span)
            }
            PrimId::Hbox | PrimId::Vbox | PrimId::Vtop | PrimId::Vcenter => {
                let kind = match prim {
                    PrimId::Hbox => BoxKind::H,
                    PrimId::Vtop => BoxKind::Vtop,
                    _ => BoxKind::V,
                };
                self.begin_box(kind, BoxContext::Append, span)
            }
            PrimId::BoxUse | PrimId::CopyBox | PrimId::Unhbox | PrimId::Unhcopy
            | PrimId::Unvbox | PrimId::Unvcopy => {
                let idx = self.scan_register_num();
                let data = self.eqtb.box_reg(idx).cloned();
                // §1079, §1110: `\box` and `\unhbox` leave the register void.
                if matches!(prim, PrimId::BoxUse | PrimId::Unhbox | PrimId::Unvbox) {
                    self.eqtb.replace_box_reg_in_place(idx, None);
                }
                let unwrap = !matches!(prim, PrimId::BoxUse | PrimId::CopyBox);
                if matches!(prim, PrimId::Unhbox | PrimId::Unhcopy) {
                    self.in_hmode_hint = true;
                }
                self.box_end(data, BoxContext::Append, unwrap, span)
            }
            PrimId::LastBox => {
                self.approximate(span, "\\lastbox: not removed (returns void)");
                None
            }
            PrimId::Wd | PrimId::Ht | PrimId::Dp => {
                // §1247: the dimension is changed in the box itself (no assignment, so no
                // save stack entry); a void register stays void.
                let _ = self.take_global_flag();
                let idx = self.scan_register_num();
                self.consume_optional_equals();
                let val = self.read_stream_dimen();
                if let Some(cur) = self.eqtb.box_reg(idx) {
                    let mut cur = (**cur).clone();
                    match prim {
                        PrimId::Wd => cur.width = val,
                        PrimId::Ht => cur.height = val,
                        _ => cur.depth = val,
                    }
                    self.eqtb.replace_box_reg_in_place(idx, Some(Arc::new(cur)));
                }
                self.flush_after_assignment();
                None
            }
            PrimId::Raise | PrimId::Lower | PrimId::MoveLeft | PrimId::MoveRight => {
                // tex.web §1073: the box is shifted by the amount (down for `\lower`, right
                // for `\moveright`).
                let amount = self.read_stream_dimen();
                let context = match prim {
                    PrimId::Raise => BoxContext::Shift(-amount),
                    PrimId::Lower => BoxContext::Shift(amount),
                    PrimId::MoveLeft => BoxContext::MoveRight(-amount),
                    _ => BoxContext::MoveRight(amount),
                };
                self.scan_box(context, span)
            }
            PrimId::CharPrim => {
                let code = self.read_integer().clamp(0, 255) as u8;
                let ch = decode_cmr_slot_to_unicode(code);
                self.in_hmode_hint = true;
                Some(StomachCommand::Char {
                    ch,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::Accent => {
                let acc_code = self.read_integer();
                let base_toks = self.read_macro_arg();
                let base_str = self.tokens_to_plain_text(&base_toks);
                let combined = apply_tex_accent(acc_code, base_str.chars().next().unwrap_or(' '));
                self.in_hmode_hint = true;
                Some(StomachCommand::Char {
                    ch: combined,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::Discretionary => {
                let pre = self.read_general_box_group();
                let post = self.read_general_box_group();
                let nobrk = self.read_general_box_group();
                if !pre.is_empty() || !post.is_empty() {
                    self.approximate(span, "\\discretionary: only the no-break text is set");
                }
                self.push_tokens(nobrk);
                None
            }
            PrimId::Halign => {
                if self.try_consume_keyword("to") || self.try_consume_keyword("spread") {
                    let _ = self.read_stream_dimen();
                    self.approximate(span, "\\halign to/spread: target width ignored");
                }
                self.in_hmode_hint = false;
                let (col_aligns, rows) = self.parse_halign_body();
                let mut spec = TableSpec::from_aligns(&col_aligns, 1000);
                spec.is_halign = true;
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::AlignmentTable {
                    spec,
                    col_aligns,
                    rows,
                    centered: false,
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::Cr | PrimId::Crcr | PrimId::Noalign | PrimId::Omit | PrimId::Span => None,
            PrimId::Insert => {
                let ins_num = self.read_integer();
                let txt = self.capture_dynamic_insert_text();
                if ins_num == 254 && !txt.is_empty() {
                    return Some(StomachCommand::Footnote {
                        marker: String::new(),
                        inline_superscript: false,
                        text: txt,
                        rich: Vec::new(),
                        font_size: Scaled::from_pt_f64(8.0),
                        span,
                    });
                }
                if !txt.is_empty() {
                    self.approximate(span, "\\insert: non-footnote insertion dropped");
                }
                None
            }
            PrimId::Footnote => {
                let num_opt = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<i32>().ok());
                let body = self.read_macro_arg();
                if self.in_maketitle_eval() && num_opt.is_none() {
                    return self.emit_thanks_in_eval(body, false, span);
                }
                let txt = self.tokens_to_plain_text(&body);
                let n = match num_opt {
                    Some(v) => v,
                    None => {
                        let v = self.eqtb.count(CountReg::FOOTNOTE_NO) + 1;
                        self.eqtb.set_count(CountReg::FOOTNOTE_NO, v, true);
                        v
                    }
                };
                let marker = self.format_current_footnote_marker(n);
                let fn_sz = Scaled::from_pt_f64((self.base_font_pt - 2.0).clamp(7.5, 10.0));
                let rich = self.eval_tokens_to_inlines(body, fn_sz, false, span);
                self.in_hmode_hint = true;
                Some(StomachCommand::Footnote {
                    marker,
                    inline_superscript: true,
                    text: txt,
                    rich,
                    font_size: fn_sz,
                    span,
                })
            }
            PrimId::Shipout => {
                let ctx = if self.eqtb.count(CountReg::TEX_OUTPUT_ROUTINE) != 0 {
                    BoxContext::ShipOut
                } else {
                    BoxContext::Discard
                };
                self.scan_box(ctx, span)
            }
            PrimId::Patterns => {
                let grp = self.read_general_box_group();
                let txt = self.tokens_to_plain_text(&grp);
                for pat in txt.split_whitespace() {
                    self.hyphenation.insert_pattern(pat);
                }
                None
            }
            PrimId::Hyphenation => {
                let grp = self.read_general_box_group();
                let txt = self.tokens_to_plain_text(&grp);
                for exc in txt.split_whitespace() {
                    self.hyphenation.insert_exception(exc);
                }
                None
            }
            PrimId::Special => {
                // pdfTeX ignores non-PDF \special's too ("Non-PDF special ignored!").
                let _ = self.read_expanded_general_string();
                None
            }
            PrimId::Message => {
                let text = self.read_expanded_general_string();
                let text = self.printable_for_output(&text);
                self.transcript.message(&text);
                None
            }
            PrimId::ErrMessage => {
                let text = self.read_expanded_general_string();
                let text = self.printable_for_output(&text);
                self.report(Severity::Error, span, text);
                None
            }
            PrimId::MathOnly => {
                // tex.web §1046 insert_dollar_sign: a math-only command outside math.
                let esc = self.escape_prefix_str();
                let name = self.bound_prim_name(cs_id);
                self.report(Severity::Error, span, format!("Missing $ inserted (before {esc}{name})"));
                None
            }
            PrimId::PdfExtension => {
                let name = self.bound_prim_name(cs_id);
                self.pdf_extension(name);
                None
            }
            PrimId::PdfLastItem => {
                // §1049 report_illegal_case
                let esc = self.escape_prefix_str();
                let name = self.bound_prim_name(cs_id);
                self.report(Severity::Error, span, format!("You can't use `{esc}{name}' here"));
                None
            }
            PrimId::PdfFontCharInt => {
                let _ = self.take_global_flag();
                let _ = self.read_font_ident();
                let _ = self.scan_char_num();
                self.consume_optional_equals();
                let _ = self.read_integer();
                self.flush_after_assignment();
                None
            }
            PrimId::PdfNoLigatures => {
                let _ = self.read_font_ident();
                None
            }
            PrimId::ItalicCorrection => Some(StomachCommand::ItalicCorrection),
            PrimId::NoOpPrimitive | PrimId::PdfConvert | PrimId::PdfPrimitive => None,
            PrimId::CopyFont => {
                // \pdfcopyfont\cs\font, \letterspacefont\cs\font n: the copy shares the font.
                let global = self.take_global_flag();
                let name = self.bound_prim_name(cs_id);
                let mut target = None;
                while let Some(t) = self.next_raw_token() {
                    if !matches!(t.kind, TokenKind::Char { cat: CatCode::Space, .. }) {
                        target = self.token_to_definable_cs(t);
                        break;
                    }
                }
                let fk = self.read_font_ident();
                if name == "letterspacefont" {
                    let _ = self.read_integer();
                }
                if let Some(id) = target {
                    self.eqtb.set_cs(id, CsBinding::FontDef(fk.tfm_id), global);
                }
                self.flush_after_assignment();
                None
            }
            PrimId::FrenchSpacing | PrimId::NonFrenchSpacing => {
                // latex.ltx: \frenchspacing sets these \sfcode's to 1000; \nonfrenchspacing to
                // 3000 (.?!), 2000 (:), 1500 (;), 1250 (,).
                let french = prim == PrimId::FrenchSpacing;
                for (c, sf) in [('.', 3000), ('?', 3000), ('!', 3000), (':', 2000), (';', 1500), (',', 1250)] {
                    let v = if french { 1000 } else { sf };
                    self.eqtb.set_code(CodeTable::SfCode, c as usize, v, false);
                }
                None
            }
            PrimId::AtSpaceFactor => {
                // latex.ltx: \def\@{\spacefactor\@m{}}
                if self.in_hmode_hint {
                    self.eqtb.set_count(CountReg::SPACE_FACTOR, 1000, false);
                }
                Some(StomachCommand::CharBoundary)
            }
            PrimId::RaggedRight | PrimId::RaggedLeft => {
                // latex.ltx \raggedright: \rightskip 0pt plus 1fil, \leftskip 0pt,
                // \finalhyphendemerits 0, \parindent 0pt (\raggedleft swaps the skips).
                let fil = GlueSpec { width: Scaled::ZERO, stretch: Scaled::ONE_PT, stretch_order: GlueOrder::Fil, shrink: Scaled::ZERO, shrink_order: GlueOrder::Normal };
                let (l, r) = if prim == PrimId::RaggedRight { (GlueSpec::ZERO, fil) } else { (fil, GlueSpec::ZERO) };
                self.eqtb.set_skip(SkipReg::LEFT_SKIP, l, false);
                self.eqtb.set_skip(SkipReg::RIGHT_SKIP, r, false);
                self.eqtb.set_count(CountReg::FINAL_HYPHEN_DEMERITS, 0, false);
                self.eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, false);
                if self.local_centering_active() {
                    self.set_local_centering_flag(false);
                    return Some(StomachCommand::SetCentering(false));
                }
                None
            }
            PrimId::TextSymbol => self.prim_text_symbol(cs_id, span),
            PrimId::DeferredEndGroup => {
                self.close_group();
                None
            }
            PrimId::MaybeItalicCorrection => {
                // latex.ltx \maybe@ic: if the current font is upright and the next token is
                // not in \nocorrlist (`,` and `.`), add the italic correction of the last
                // character (\sw@slant moves a trailing skip and penalty after it).
                let fk = self.eqtb.font();
                let slant = self.fonts.tfm_for_key(fk).font_dimen(1, fk.size_sp);
                if slant.sp() > 0 || !self.in_hmode_hint {
                    return None;
                }
                let next = self.next_raw_token();
                if let Some(t) = next {
                    self.back_input(t);
                    if matches!(t.kind, TokenKind::Char { ch: ',' | '.', .. }) {
                        return None;
                    }
                }
                Some(StomachCommand::MaybeItalicCorrection)
            }
            PrimId::FlushBottom | PrimId::RaggedBottom => {
                let v = i32::from(prim == PrimId::FlushBottom);
                let global = core::mem::take(&mut self.pending_global);
                self.eqtb.set_count(CountReg::FLUSH_BOTTOM, v, global);
                None
            }
            PrimId::TypeOut => {
                // LaTeX `\typeout`: `\immediate\write` to an unopened stream (terminal and log).
                let raw = self.scan_general_text();
                let exp = self.expand_token_vec(raw);
                let written = self.tokens_to_write_string(&exp);
                self.transcript.write_line(Selector::TermAndLog, &written);
                None
            }
            PrimId::Write => self.prim_write(false),
            PrimId::Read | PrimId::ReadLine => self.prim_read(prim, span),
            PrimId::OpenIn => {
                let stream = self.read_integer();
                self.consume_optional_equals();
                let fname = self.read_input_filename();
                if (0..=15).contains(&stream) {
                    if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(&fname) {
                        let text = String::from_utf8_lossy(&bytes);
                        let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
                        self.open_in[stream as usize] = Some((lines, 0));
                    } else {
                        self.open_in[stream as usize] = None;
                    }
                }
                None
            }
            PrimId::OpenOut => {
                let stream = self.read_integer();
                self.consume_optional_equals();
                let fname = self.read_input_filename();
                if (0..=15).contains(&stream) {
                    let norm = Self::normalize_scratch_filename(&fname).to_string();
                    self.scratch_files.insert(norm.clone(), Vec::new());
                    self.open_out[stream as usize] = Some(norm);
                }
                None
            }
            PrimId::CloseIn => {
                let stream = self.read_integer();
                if (0..=15).contains(&stream) {
                    self.open_in[stream as usize] = None;
                }
                None
            }
            PrimId::CloseOut => {
                let stream = self.read_integer();
                if (0..=15).contains(&stream) {
                    self.open_out[stream as usize] = None;
                }
                None
            }
            PrimId::EndJob | PrimId::Dump => Some(StomachCommand::EndDocument),
            PrimId::DocumentClass => self.prim_document_class_with_cite_hook(span),
            PrimId::UsePackage => self.prim_use_package_with_cite_hook(span),
            PrimId::Title => {
                let opt = self.try_read_bracket_tokens();
                let raw = self.read_macro_arg();
                self.capture_acm_title(opt.as_deref(), &raw, span);
                self.capture_science_title(opt, raw.clone(), span);
                self.set_title_tokens(raw, span);
                None
            }
            PrimId::Author => {
                let opt = self.try_read_bracket_tokens();
                let raw = self.read_macro_arg();
                if !self.capture_science_author(opt.clone(), raw.clone(), span) {
                    self.set_or_append_author_tokens(opt, raw, None, span);
                }
                None
            }
            PrimId::Date => {
                let _ = self.try_read_bracket_tokens();
                let raw = self.read_macro_arg();
                self.set_date_tokens(raw, span);
                self.eqtb.set_count(CountReg::LAYOUT_CLASS, self.eqtb.count(CountReg::LAYOUT_CLASS) | 256, true);
                None
            }
            PrimId::MakeTitle => self.prim_maketitle(cs_id, span),
            PrimId::Section
            | PrimId::Subsection
            | PrimId::Subsubsection
            | PrimId::ParagraphHeading => self.dispatch_section_with_journal_hooks(prim, cs_id, span),
            PrimId::BeginEnv => self.prim_begin_env(span),
            PrimId::EndEnv => self.prim_end_env(span),
            PrimId::Item => self.prim_item(span),
            PrimId::Caption => self.prim_caption(span),
            PrimId::EndCaption => {
                self.in_hmode_hint = false;
                Some(StomachCommand::EndCaption)
            }
            PrimId::Centering => {
                self.set_local_centering_flag(true);
                Some(StomachCommand::SetCentering(true))
            }
            PrimId::Label => {
                let key = self.read_braced_or_word_text().trim().to_string();
                let val = self.last_ref_value.clone();
                let kind = if self.last_ref_kind.is_empty() {
                    Self::infer_kind_from_label_prefix(&key)
                } else {
                    self.last_ref_kind.clone()
                };
                let pg = self.eqtb.count(CountReg::PAGE_NO).max(1);
                self.labels.insert(key.clone(), val.clone());
                self.label_kinds.insert(key.clone(), kind);
                self.label_pages.insert(key.clone(), pg);
                Some(StomachCommand::RecordLabel { key, value: val })
            }
            PrimId::Ref | PrimId::EqRef => {
                let key = self.read_braced_or_word_text();
                let kt = key.trim();
                let resolved = self
                    .labels
                    .get(kt)
                    .cloned()
                    .unwrap_or_else(|| "??".into());
                let formatted = if prim == PrimId::EqRef {
                    format!("({resolved})")
                } else {
                    resolved
                };
                if self.hyperref_cfg.enabled {
                    let dest = format!("label:{kt}");
                    return self.emit_hyperlink_with_text(
                        LinkTarget::InternalDest(dest),
                        &formatted,
                        self.hyperref_cfg.link_rgba,
                        self.hyperref_cfg.link_border_rgba,
                        false,
                        span,
                    );
                }
                self.push_tokens(Self::str_to_tokens(&formatted, span));
                None
            }
            PrimId::Cite => self.prim_cite(span),
            PrimId::BibItem => self.prim_bibitem(span),
            PrimId::TextBf | PrimId::TextIt | PrimId::Emph | PrimId::TextTt | PrimId::TextRm => self.prim_text_bf(prim, span),
            PrimId::SwitchBf => {
                let cur = self.eqtb.font();
                let fk = if self.fonts.slot_tfm_name(cur.tfm_id).starts_with("cmss") {
                    self.select_cmss_font(cur.size_sp, true)
                } else {
                    self.apply_font_style_transform(FontStyle::Bold)
                };
                self.eqtb.set_font(fk, false);
                None
            }
            PrimId::SwitchIt => {
                let fk = self.apply_font_style_transform(FontStyle::Italic);
                self.eqtb.set_font(fk, false);
                None
            }
            PrimId::SwitchTt => {
                let fk = FontKey::styled(FontStyle::Typewriter, self.eqtb.font().size_sp);
                self.eqtb.set_font(fk, false);
                None
            }
            PrimId::SwitchRm => {
                let fk = FontKey::styled(FontStyle::Roman, self.eqtb.font().size_sp);
                self.eqtb.set_font(fk, false);
                None
            }
            PrimId::SizeTiny => {
                self.set_latex_size(LatexSize::Tiny);
                None
            }
            PrimId::SizeScript => {
                self.set_latex_size(LatexSize::Script);
                None
            }
            PrimId::SizeFootnote => {
                self.set_latex_size(LatexSize::Footnote);
                None
            }
            PrimId::SizeSmall => {
                self.set_latex_size(LatexSize::Small);
                None
            }
            PrimId::SizeNormal => {
                self.set_latex_size(LatexSize::Normal);
                None
            }
            PrimId::SizeLarge1 => {
                self.set_latex_size(LatexSize::Large);
                None
            }
            PrimId::SizeLarge2 => {
                self.set_latex_size(LatexSize::Large2);
                None
            }
            PrimId::SizeLarge3 => {
                self.set_latex_size(LatexSize::Large3);
                None
            }
            PrimId::SizeHuge1 => {
                self.set_latex_size(LatexSize::Huge);
                None
            }
            PrimId::SizeHuge2 => {
                self.set_latex_size(LatexSize::Huge2);
                None
            }
            PrimId::Color => {
                let model_opt = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t));
                let cname = self.read_braced_or_word_text();
                let rgba = if let Some(m) = model_opt {
                    crate::color::parse_color_model(&m, &cname)
                        .unwrap_or_else(|| self.color_palette.resolve(&cname))
                } else {
                    self.color_palette.resolve(&cname)
                };
                self.eqtb.set_color_rgba(rgba, false);
                None
            }
            PrimId::DefineColor => {
                let _ = self.try_read_bracket_tokens();
                let name = self.read_braced_or_word_text();
                let model = self.read_braced_or_word_text();
                let spec = self.read_braced_or_word_text();
                self.color_palette.define_color(&name, &model, &spec);
                None
            }
            PrimId::ColorLet => {
                let _ = self.try_read_bracket_tokens();
                let name = self.read_braced_or_word_text();
                let _ = self.try_read_bracket_tokens();
                let expr = self.read_braced_or_word_text();
                self.color_palette.colorlet(&name, &expr);
                None
            }
            PrimId::ColorBox => {
                let _ = self.try_read_bracket_tokens();
                let bg = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                let fill_rgba = self.color_palette.resolve(&bg);
                let content = self.eval_table_cell(body);
                self.in_hmode_hint = true;
                Some(StomachCommand::ColoredBox {
                    fill_rgba,
                    frame_rgba: None,
                    content,
                    span,
                })
            }
            PrimId::FColorBox => {
                let _ = self.try_read_bracket_tokens();
                let border = self.read_braced_or_word_text();
                let bg = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                let frame_rgba = Some(self.color_palette.resolve(&border));
                let fill_rgba = self.color_palette.resolve(&bg);
                let content = self.eval_table_cell(body);
                self.in_hmode_hint = true;
                Some(StomachCommand::ColoredBox {
                    fill_rgba,
                    frame_rgba,
                    content,
                    span,
                })
            }
            PrimId::PageColor => {
                let _ = self.try_read_bracket_tokens();
                let bg = self.read_braced_or_word_text();
                let rgba = self.color_palette.resolve(&bg);
                self.eqtb.set_count(CountReg::PAGE_BG_RGBA, rgba as i32, true);
                None
            }
            PrimId::GraphicsPath => self.prim_graphics_path(),
            PrimId::IncludeGraphics => {
                let star = self.consume_optional_star();
                let bracket_s = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_serialized_tex(&t))
                    .unwrap_or_default();
                let opt_s = if star {
                    if bracket_s.is_empty() {
                        String::from("clip=true")
                    } else {
                        format!("clip=true,{bracket_s}")
                    }
                } else {
                    bracket_s
                };
                let raw_file = self.read_braced_or_word_text();
                self.in_hmode_hint = true;
                Some(self.build_includegraphics_cmd(&opt_s, &raw_file, span))
            }
            PrimId::RotateBox => {
                let _ = self.try_read_bracket_tokens();
                let deg = self.read_braced_or_word_text();
                let body = self.read_macro_arg();
                if deg.trim().parse::<f64>().map_or(true, |d| d % 360.0 != 0.0) {
                    self.approximate(span, "\\rotatebox: rotation dropped");
                }
                self.push_tokens(body);
                None
            }
            PrimId::ScaleBox => self.prim_scale_box(span),
            PrimId::ResizeBox => self.prim_resize_box(cs_id, span),
            PrimId::UseTikzLibrary => {
                // `\usetikzlibrary{positioning,calc}` / `\pgfplotsset{...}` / `\tikzset{...}`:
                // read raw macro arg so `#1` inside `.code` / `.style` is not expanded.
                let name = self.bound_prim_name(cs_id).to_string();
                let _ = self.try_read_bracket_tokens();
                let raw = self.read_macro_arg();
                if name == "tikzset" {
                    let kv = self.tokens_to_serialized_tex(&raw);
                    self.append_preamble_tikz_style(&kv, span);
                }
                None
            }
            PrimId::HyperSetup => {
                let raw = self.read_macro_arg();
                let cfg_str = if raw.len() == 1 {
                    let exp = self.expand_token_vec(raw);
                    self.tokens_to_plain_text(&exp)
                } else {
                    self.tokens_to_plain_text(&raw)
                };
                self.hyperref_cfg.enabled = true;
                self.apply_hypersetup_str(&cfg_str);
                None
            }
            PrimId::Href => {
                let _ = self.try_read_raw_lstlisting_brackets();
                let raw_url = self.read_verbatim_url_arg(false);
                let url = Self::normalize_href_url(&raw_url);
                let body_toks = self.read_macro_arg();
                self.emit_hyperlink_with_tokens(
                    LinkTarget::ExternalUrl(url),
                    body_toks,
                    self.hyperref_cfg.url_rgba,
                    self.hyperref_cfg.url_border_rgba,
                    false,
                    span,
                )
            }
            PrimId::Url => {
                let (is_doi, is_path) = {
                    let cs_name = self.interner.resolve(cs_id);
                    (cs_name == "doi", cs_name == "path")
                };
                if is_doi
                    && self.is_acm_or_sigalt_class()
                    && !self.acm_maketitle_done()
                    && !self.in_hmode_hint
                {
                    let v = self.read_verbatim_url_arg(false);
                    self.set_internal_str("__ftx_acm_doi", v.trim(), span);
                    return None;
                }
                let is_path_without_hyperref = is_path && !self.hyperref_cfg.enabled;
                let url = self.read_verbatim_url_arg(true);
                let u_trim = url.trim().to_string();
                let use_mono = !self.is_acmart_class() && !is_path_without_hyperref;
                if self.hyperref_cfg.enabled {
                    self.emit_hyperlink_with_text(
                        LinkTarget::ExternalUrl(u_trim.clone()),
                        &u_trim,
                        self.hyperref_cfg.url_rgba,
                        self.hyperref_cfg.url_border_rgba,
                        use_mono,
                        span,
                    )
                } else {
                    let pen_id = self.interner.intern("penalty");
                    let relax_id = self.interner.intern("relax");
                    let mut seq = Vec::with_capacity(u_trim.len() * 2 + 4);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    if use_mono {
                        let tt_id = self.interner.intern("ttfamily");
                        seq.push(Token::new(TokenKind::ControlSeq(tt_id), span));
                    }
                    Self::push_breakable_url_tokens(&mut seq, &u_trim, pen_id, relax_id, span);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(seq);
                    self.in_hmode_hint = true;
                    None
                }
            }
            PrimId::Hyperref => {
                let key = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t))
                    .unwrap_or_default();
                let text = self.read_braced_or_word_text();
                self.emit_hyperlink_with_text(
                    LinkTarget::InternalDest(format!("label:{}", key.trim())),
                    &text,
                    self.hyperref_cfg.link_rgba,
                    self.hyperref_cfg.link_border_rgba,
                    false,
                    span,
                )
            }
            PrimId::AutoRef | PrimId::Cref | PrimId::CrefCap => {
                let _ = self.consume_optional_star();
                let keys_raw = self.read_braced_or_word_text();
                let cap = prim != PrimId::Cref;
                let (formatted, first_key) = self.format_cleveref(&keys_raw, cap);
                if self.hyperref_cfg.enabled {
                    if let Some(fk) = first_key {
                        return self.emit_hyperlink_with_text(
                            LinkTarget::InternalDest(format!("label:{fk}")),
                            &formatted,
                            self.hyperref_cfg.link_rgba,
                            self.hyperref_cfg.link_border_rgba,
                            false,
                            span,
                        );
                    }
                }
                self.push_tokens(Self::str_to_tokens(&formatted, span));
                None
            }
            PrimId::PageRef => {
                let key = self.read_braced_or_word_text();
                let kt = key.trim();
                let pg = self
                    .label_pages
                    .get(kt)
                    .map(|p| p.to_string())
                    .unwrap_or_else(|| "1".into());
                if self.hyperref_cfg.enabled {
                    return self.emit_hyperlink_with_text(
                        LinkTarget::InternalDest(format!("label:{kt}")),
                        &pg,
                        self.hyperref_cfg.link_rgba,
                        self.hyperref_cfg.link_border_rgba,
                        false,
                        span,
                    );
                }
                self.push_tokens(Self::str_to_tokens(&pg, span));
                None
            }
            PrimId::TwoColumn => {
                self.apply_conference_twocolumn_geometry();
                if let Some(hdr_toks) = self.try_read_bracket_tokens() {
                    self.open_group();
                    let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
                    self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, false);
                    self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, full_tw, false);
                    let par_id = self.interner.intern("par");
                    let end_id = self.interner.intern("__ferritex_endspanhdr");
                    let mut seq = hdr_toks;
                    seq.push(Token::new(TokenKind::ControlSeq(par_id), span));
                    seq.push(Token::new(TokenKind::ControlSeq(end_id), span));
                    self.push_tokens(seq);
                    return Some(StomachCommand::SetColumns {
                        columns: 2,
                        spanning_header: true,
                    });
                }
                Some(StomachCommand::SetColumns {
                    columns: 2,
                    spanning_header: false,
                })
            }
            PrimId::EndSpanningHeader => {
                self.close_group();
                Some(StomachCommand::EndSpanningHeader)
            }
            PrimId::OneColumn => {
                self.eqtb.set_count(CountReg::COLUMN_COUNT, 1, true);
                let full_tw = self.eqtb.dimen(DimenReg::FULL_TEXTWIDTH);
                if full_tw.sp() > 0 {
                    self.eqtb.set_dimen(DimenReg::HSIZE, full_tw, true);
                    self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, full_tw, true);
                    self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, full_tw, true);
                }
                Some(StomachCommand::SetColumns {
                    columns: 1,
                    spanning_header: false,
                })
            }
            PrimId::ColumnBreak => Some(StomachCommand::ColumnBreak),
            PrimId::EndLinkInternal | PrimId::PdfEndLink => Some(StomachCommand::EndLink),
            PrimId::TikzInline => self.prim_tikz_inline(span),
            PrimId::PdfXImage => self.prim_pdf_x_image(span),
            PrimId::PdfRefXImage => self.prim_pdf_ref_x_image(span),
            PrimId::PdfLiteral => {
                while self.try_consume_keyword("direct") || self.try_consume_keyword("page") {}
                let raw = self.read_expanded_general_string();
                Some(StomachCommand::PdfLiteralCmd { raw, span })
            }
            PrimId::PdfSave => Some(StomachCommand::PdfLiteralCmd {
                raw: String::from("q"),
                span,
            }),
            PrimId::PdfRestore => Some(StomachCommand::PdfLiteralCmd {
                raw: String::from("Q"),
                span,
            }),
            PrimId::PdfSetMatrix => {
                let m = self.read_expanded_general_string();
                Some(StomachCommand::PdfLiteralCmd {
                    raw: format!("{} 0 0 cm", m.trim()),
                    span,
                })
            }
            PrimId::PdfColorstack => {
                let stack_id = self.read_integer().max(0) as usize;
                while self.color_stacks.len() <= stack_id {
                    self.color_stacks.push(vec![0x0000_00ff]);
                }
                if self.try_consume_keyword("push") {
                    let cmd_s = self.read_expanded_general_string();
                    let rgba = parse_pdf_color_cmd(&cmd_s).unwrap_or(0x0000_00ff);
                    self.color_stacks[stack_id].push(rgba);
                    self.eqtb.set_color_rgba(rgba, false);
                } else if self.try_consume_keyword("pop") {
                    if self.color_stacks[stack_id].len() > 1 {
                        self.color_stacks[stack_id].pop();
                    }
                    let top = *self.color_stacks[stack_id].last().unwrap_or(&0x0000_00ff);
                    self.eqtb.set_color_rgba(top, false);
                } else if self.try_consume_keyword("set") {
                    let cmd_s = self.read_expanded_general_string();
                    let rgba = parse_pdf_color_cmd(&cmd_s).unwrap_or(0x0000_00ff);
                    if let Some(last) = self.color_stacks[stack_id].last_mut() {
                        *last = rgba;
                    }
                    self.eqtb.set_color_rgba(rgba, false);
                } else {
                    let _ = self.try_consume_keyword("current");
                }
                None
            }
            PrimId::PdfDest => {
                let dest_name = if self.try_consume_keyword("name") {
                    self.read_expanded_general_string()
                } else if self.try_consume_keyword("num") {
                    format!("num:{}", self.read_integer())
                } else {
                    String::from("dest")
                };
                // Consume zoom spec (`xyz`, `fit`, `fith`, `fitb`, etc.)
                for kw in ["xyz", "fitbh", "fitbv", "fith", "fitv", "fitb", "fit"] {
                    if self.try_consume_keyword(kw) {
                        if kw == "xyz" && self.try_consume_keyword("zoom") {
                            let _ = self.read_integer();
                        }
                        break;
                    }
                }
                Some(StomachCommand::AnchorDest { name: dest_name })
            }
            PrimId::PdfStartLink => self.prim_pdf_start_link(span),
            PrimId::PdfOutline => {
                while self.try_consume_keyword("attr") {
                    let _ = self.read_expanded_general_string();
                }
                let _ = self.try_consume_keyword("goto");
                let dest = if self.try_consume_keyword("name") {
                    self.read_expanded_general_string()
                } else if self.try_consume_keyword("num") {
                    format!("num:{}", self.read_integer())
                } else {
                    String::from("top")
                };
                if self.try_consume_keyword("count") {
                    let _ = self.read_integer();
                }
                let title = self.read_expanded_general_string();
                Some(StomachCommand::BookmarkOutline {
                    level: 1,
                    title,
                    dest,
                })
            }
            PrimId::TextColor => self.prim_text_color(span),
            PrimId::SetLength | PrimId::AddToLength => self.prim_set_length(prim),
            PrimId::SetCounter | PrimId::AddToCounter => {
                let cname = self.read_braced_or_word_text();
                let val = self
                    .read_braced_or_word_text()
                    .trim()
                    .parse::<i32>()
                    .unwrap_or(0);
                let reg = self.ensure_latex_counter(cname.trim());
                let next = if prim == PrimId::AddToCounter {
                    self.eqtb.count(reg) + val
                } else {
                    val
                };
                self.eqtb.set_count(reg, next, true);
                None
            }
            PrimId::StepCounter => {
                let cname = self.read_braced_or_word_text();
                let reg = self.ensure_latex_counter(cname.trim());
                let next = self.eqtb.count(reg) + 1;
                self.eqtb.set_count(reg, next, true);
                self.last_ref_value = next.to_string();
                None
            }
            // §1224 `register`: `\count<n>=...` etc.
            PrimId::Count | PrimId::Dimen | PrimId::Skip | PrimId::Muskip => {
                let global = self.take_global_flag();
                let level = match prim {
                    PrimId::Count => Level::Int,
                    PrimId::Dimen => Level::Dimen,
                    PrimId::Skip => Level::Glue,
                    _ => Level::Mu,
                };
                self.assign_register_prim(level, global);
                None
            }
            // §1226 `toks_register`
            PrimId::Toks => {
                let global = self.take_global_flag();
                let slot = reg_slot(self.scan_register_num());
                self.assign_toks(slot, global);
                None
            }
            PrimId::Mark => {
                // tex.web §1101: scan_toks(false, true).
                let exp = self.scan_toks_expanded();
                self.marks_store.insert(0, exp);
                None
            }
            PrimId::Marks => {
                let cls = self.read_integer().max(0) as usize;
                let exp = self.scan_toks_expanded();
                self.marks_store.insert(cls, exp);
                None
            }
            PrimId::Vadjust => {
                let grp = self.read_general_box_group();
                if !grp.is_empty() {
                    self.approximate(span, "\\vadjust: material set inline");
                }
                self.push_tokens(grp);
                None
            }
            PrimId::Vsplit => {
                let _idx = self.read_integer();
                let _ = self.try_consume_keyword("to");
                let _ = self.read_stream_dimen();
                self.approximate(span, "\\vsplit: not implemented (box stays empty)");
                None
            }
            PrimId::ParShape => {
                let _ = self.take_global_flag();
                self.consume_optional_equals();
                let n = self.read_integer().max(0) as usize;
                // tex.web §1248: `get_node(2n+1)` for the shape overflows main memory first.
                if n.saturating_mul(2).saturating_add(1) > self.guard.limits.main_memory {
                    self.overflow("main memory size", self.guard.limits.main_memory);
                    return None;
                }
                for _ in 0..(n * 2) {
                    let _ = self.read_stream_dimen();
                }
                if n > 0 {
                    self.approximate(span, "\\parshape: ignored");
                }
                self.flush_after_assignment();
                None
            }
            PrimId::InteractionCmd => None,
            PrimId::ShowIgnore => {
                let _ = self.next_raw_token();
                None
            }
            PrimId::Show => {
                if let Some(t) = self.next_raw_token() {
                    let meaning = self.format_meaning(t);
                    let head = match self.control_sequence_name(&t) {
                        Some(n) => format!("> {n}="),
                        None => String::from("> "),
                    };
                    self.transcript.print_nl(Selector::TermAndLog, &head);
                    // TeX §296: a macro's parameter text and body follow "macro:" on a new line.
                    if let Some(rest) = meaning.find("macro:").map(|i| i + "macro:".len()) {
                        let (kind, body) = meaning.split_at(rest);
                        self.transcript.print(Selector::TermAndLog, kind);
                        self.transcript.print_ln(Selector::TermAndLog);
                        self.transcript.print(Selector::TermAndLog, body);
                    } else {
                        self.transcript.print(Selector::TermAndLog, &meaning);
                    }
                    self.transcript.print_char(Selector::TermAndLog, '.');
                    self.transcript.print_ln(Selector::TermAndLog);
                }
                None
            }
            PrimId::ShowThe => {
                let toks = self.eval_the_tokens(span);
                let text = self.tokens_to_serialized_tex(&toks);
                self.transcript.print_nl(Selector::TermAndLog, "> ");
                self.transcript.print(Selector::TermAndLog, &text);
                self.transcript.print_char(Selector::TermAndLog, '.');
                self.transcript.print_ln(Selector::TermAndLog);
                None
            }
            PrimId::ShowBox => {
                let n = self.read_integer();
                self.transcript
                    .print_nl(Selector::TermAndLog, &format!("> \\box{n}= (box display not implemented)"));
                self.transcript.print_ln(Selector::TermAndLog);
                None
            }
            PrimId::ShowLists => None,
            PrimId::PdfNoopGroup => {
                let _ = self.read_general_box_group();
                None
            }
            PrimId::DeclareMathOperator => self.prim_declare_math_operator(span),
            PrimId::TheoremStyle => {
                let st = self.read_braced_or_word_text();
                self.theorem_style = match st.trim() {
                    "definition" => TheoremStyleKind::Definition,
                    "remark" => TheoremStyleKind::Remark,
                    _ => TheoremStyleKind::Plain,
                };
                None
            }
            PrimId::NewTheorem => self.prim_new_theorem(),
            PrimId::BibStyle => {
                let style = self.read_braced_or_word_text();
                self.note_bib_style(&style);
                None
            }
            PrimId::NewBlock => {
                self.in_hmode_hint = true;
                Some(StomachCommand::Space {
                    font: self.eqtb.font(),
                    non_breaking: false,
                    span,
                })
            }
            PrimId::Bibliography => {
                let bib_arg = self.read_braced_or_word_text();
                // LaTeX reads `\jobname.bbl` (the argument names the .bib files for BibTeX);
                // `<argument>.bbl` is kept as a fallback for documents that relied on it.
                let candidates = [
                    format!("{}.bbl", self.jobname),
                    format!("{}.bbl", bib_arg.trim()),
                ];
                let mut loaded = false;
                for cand in &candidates {
                    if let Some(bytes) = self.lookup_virtual_or_vfs_bytes(cand) {
                        let fid = self.register_input_file(cand);
                        self.push_frame(InputFrame::from_source(fid, bytes, 0, 1));
                        loaded = true;
                        break;
                    }
                }
                if !loaded {
                    let missing = candidates[0].clone();
                    self.report(
                        Severity::Warning,
                        span,
                        format!("No file {missing} (run BibTeX to create it)"),
                    );
                }
                None
            }
            PrimId::LatexAccent => {
                let acc_name = self.interner.resolve(cs_id).to_string();
                let base_toks = self.read_macro_arg();
                let base_str = self.tokens_to_plain_text(&base_toks);
                let base_ch = base_str.chars().next().unwrap_or(' ');
                // An accent over nothing (`\^{}`) is the accent character alone.
                let combined = match (acc_name.as_str(), base_str.trim().is_empty()) {
                    ("^", true) => '\u{02c6}',
                    ("~", true) => '\u{02dc}',
                    _ => apply_latex_accent(&acc_name, base_ch),
                };
                self.in_hmode_hint = true;
                Some(StomachCommand::Char {
                    ch: combined,
                    font: self.eqtb.font(),
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::LatexSpecialGlyph => self.prim_latex_special_glyph(cs_id, span),
            PrimId::Advance | PrimId::Multiply | PrimId::Divide => {
                let global = self.take_global_flag();
                self.handle_arithmetic_op(prim, global);
                self.flush_after_assignment();
                None
            }
            PrimId::OpenDisplayMath => {
                self.in_hmode_hint = false;
                let (rows, env) = self.scan_display(
                    math::MathEnd {
                        bracket: true,
                        ..Default::default()
                    },
                    DisplayKind::Single,
                    false,
                );
                let (safe_offset, line) = self.current_safe_main_cursor();
                Some(StomachCommand::DisplayMath {
                    rows,
                    kind: DisplayKind::Single,
                    from_bracket: true,
                    env,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                    safe_offset,
                    line,
                })
            }
            PrimId::OpenInlineMath => {
                self.in_hmode_hint = true;
                let formula = self.scan_inline_formula(math::MathEnd {
                    paren: true,
                    ..Default::default()
                });
                Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::EscapedChar if self.interner.resolve(cs_id) == "_" => {
                // \_ is \textunderscore: \leavevmode\kern.06em\vbox{\hrule\@width.3em}.
                self.in_hmode_hint = true;
                self.push_scantokens_str("\\kern.06em\\vbox{\\hrule width.3em}", span);
                None
            }
            PrimId::EscapedChar if self.interner.resolve(cs_id) == "$" => {
                // \$ is \textdollar, from TS1 since LaTeX 2020.
                self.in_hmode_hint = true;
                let font = self.ts1_font();
                Some(StomachCommand::Char {
                    ch: '$',
                    font,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::EscapedChar => {
                let name = self.interner.resolve(cs_id);
                let ch = name.chars().next().unwrap_or(' ');
                self.in_hmode_hint = true;
                if ch == ' ' {
                    // `\ ` (tex.web §1041 `append_normal_space`): \spaceskip or the font's
                    // interword glue, whatever the space factor.
                    let space_skip = self.eqtb.skip(SkipReg::SPACE_SKIP);
                    let glue = if space_skip == GlueSpec::ZERO {
                        self.fonts.space_glue(self.eqtb.font())
                    } else {
                        space_skip
                    };
                    Some(StomachCommand::HSkip { glue, span })
                } else {
                    Some(StomachCommand::Char {
                        ch,
                        font: self.eqtb.font(),
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    })
                }
            }
            PrimId::TexLogo => {
                // latex.ltx: \TeX = T\kern-.1667em\lower.5ex\hbox{E}\kern-.125emX\@
                self.in_hmode_hint = true;
                self.push_scantokens_str("T\\kern-.1667em\\lower.5ex\\hbox{E}\\kern-.125emX\\@", span);
                None
            }
            PrimId::MakeAtLetter => {
                let g = self.take_global_flag();
                self.eqtb.set_catcode('@', CatCode::Letter, g);
                None
            }
            PrimId::MakeAtOther => {
                let g = self.take_global_flag();
                self.eqtb.set_catcode('@', CatCode::Other, g);
                None
            }
            PrimId::ExplSyntaxOn => {
                let g = self.take_global_flag();
                self.eqtb.set_catcode(' ', CatCode::Ignored, g);
                self.eqtb.set_catcode('\t', CatCode::Ignored, g);
                self.eqtb.set_catcode(':', CatCode::Letter, g);
                self.eqtb.set_catcode('_', CatCode::Letter, g);
                self.eqtb.set_catcode('~', CatCode::Space, g);
                self.eqtb.set_count(CountReg::ENDLINE_CHAR, 32, g);
                None
            }
            PrimId::ExplSyntaxOff => {
                let g = self.take_global_flag();
                self.apply_expl_syntax_off_catcodes(g);
                None
            }
            PrimId::LatexLogo => {
                // latex.ltx: L\kern-.36em{\sbox\z@ T\vbox to\ht\z@{\hbox{<\sf@size> A}\vss}}
                // \kern-.15em\TeX, with \sf@size the script size (\scriptsize).
                self.in_hmode_hint = true;
                self.push_scantokens_str(
                    "L\\kern-.36em{\\setbox0\\hbox{T}\\vbox to\\ht0{\\hbox{\\scriptsize A}\\vss}}\\kern-.15em\\TeX",
                    span,
                );
                None
            }
            PrimId::MicrotypeSetup => {
                let cfg_s = self.read_braced_or_word_text();
                let factor = self.apply_microtype_options(&cfg_s, false);
                if self.eqtb.count(CountReg::PDF_PROTRUDE_CHARS) > 0
                    && self.eqtb.rpcode_for_char('.') == 0
                {
                    self.eqtb.seed_default_microtype_protrusion(factor, false);
                }
                None
            }
            PrimId::TextLs => {
                let _ = self.consume_optional_star();
                let amt = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<i32>().ok())
                    .unwrap_or(100)
                    .clamp(-500, 1000);
                let body = self.read_macro_arg();
                self.open_group();
                self.eqtb
                    .set_count(CountReg::LETTERSPACE_PERMILLE, amt, false);
                let mut wrapped = body;
                wrapped.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                self.push_tokens(wrapped);
                None
            }
            PrimId::LsStyle => {
                self.eqtb
                    .set_count(CountReg::LETTERSPACE_PERMILLE, 100, false);
                None
            }
            PrimId::EndTextLsInternal => None,
            PrimId::MicrotypeConfigNoop => {
                // Fine-tuning of protrusion/expansion sets; the defaults are kept.
                let cname = self.interner.resolve(cs_id).to_string();
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                if cname != "DisableLigatures" {
                    let _ = self.read_macro_arg();
                }
                None
            }
            PrimId::Verb => {
                let text = self.read_raw_verb_inline(false);
                self.in_hmode_hint = true;
                Some(StomachCommand::CodeInline { text, span })
            }
            PrimId::LstInline => {
                let _ = self.try_read_raw_lstlisting_brackets();
                let text = self.read_raw_verb_inline(true);
                self.in_hmode_hint = true;
                Some(StomachCommand::CodeInline { text, span })
            }
            PrimId::LstSet => {
                let name = self.bound_prim_name(cs_id);
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                if self.peek_is_begin_group() {
                    let _ = self.read_macro_arg();
                }
                // \lstdefinelanguage/\lstdefinestyle only define; \lstset and \sisetup change
                // how later listings and quantities look.
                if matches!(name, "lstset" | "sisetup") {
                    let what = format!("\\{name}: settings ignored");
                    self.approximate(span, what);
                }
                None
            }
            PrimId::Appendix => {
                self.eqtb.set_count(CountReg::APPENDIX_MODE, 1, true);
                self.eqtb.set_count(CountReg::SECTION_NO, 0, true);
                self.eqtb.set_count(CountReg::SUBSECTION_NO, 0, true);
                self.eqtb.set_count(CountReg::SUBSUBSECTION_NO, 0, true);
                if (self.eqtb.count(crate::vm::latex::classes::LAYOUT_CLASS_REG) & 0xFF) == 10 {
                    self.set_counter_within_section("equation", true);
                    self.set_counter_within_section("figure", true);
                    self.set_counter_within_section("table", true);
                    self.eqtb.set_count(CountReg::EQUATION_NO, 0, true);
                    self.eqtb.set_count(CountReg::FIGURE_NO, 0, true);
                    self.eqtb.set_count(CountReg::TABLE_NO, 0, true);
                }
                self.define_simple_macro("thesection", 0, "\\Alph{section}", span);
                None
            }
            PrimId::IncludeOnly => {
                // Every \include'd file is typeset (as when all are listed).
                let _ = self.read_macro_arg();
                None
            }
            PrimId::Include => self.prim_include(span),
            PrimId::Affiliation => self.prim_affiliation(cs_id, span),
            PrimId::CiteT | PrimId::CiteAuthor | PrimId::CiteYear => self.prim_cite_t(prim, span),
            PrimId::SiNum | PrimId::SiAng if !self.in_math => {
                self.in_hmode_hint = true;
                let formula = self.math_command_as_formula(cs_id, span);
                Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::SiUnit if !self.in_math => {
                let opt = self.try_read_bracket_tokens();
                let u_toks = self.read_macro_arg();
                let u_exp = self.expand_zero_arg_macros(&u_toks);
                if self.si_tokens_have_non_ot1_unit(&u_exp) {
                    if opt.is_some_and(|t| !t.is_empty()) {
                        self.approximate(span, "siunitx: local [...] options ignored");
                    }
                    let seq = self.build_si_qty_tokens(None, &u_exp, span);
                    self.in_hmode_hint = true;
                    self.push_tokens(seq);
                    None
                } else {
                    let mut replay = Vec::new();
                    if let Some(ot) = opt {
                        replay.push(Token::new(
                            TokenKind::Char {
                                ch: '[',
                                cat: CatCode::Other,
                            },
                            span,
                        ));
                        replay.extend(ot);
                        replay.push(Token::new(
                            TokenKind::Char {
                                ch: ']',
                                cat: CatCode::Other,
                            },
                            span,
                        ));
                    }
                    replay.push(Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    ));
                    replay.extend(u_toks);
                    replay.push(Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    ));
                    self.push_tokens(replay);
                    self.in_hmode_hint = true;
                    let formula = self.math_command_as_formula(cs_id, span);
                    Some(StomachCommand::InlineMath {
                        formula,
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    })
                }
            }
            PrimId::SiQty
                if !self.in_math && !self.interner.resolve(cs_id).ends_with("range") =>
            {
                let opt = self.try_read_bracket_tokens();
                let v_toks = self.read_macro_arg();
                let u_toks = self.read_macro_arg();
                let u_exp = self.expand_zero_arg_macros(&u_toks);
                if self.si_tokens_have_non_ot1_unit(&u_exp) {
                    if opt.is_some_and(|t| !t.is_empty()) {
                        self.approximate(span, "siunitx: local [...] options ignored");
                    }
                    let seq = self.build_si_qty_tokens(Some(&v_toks), &u_exp, span);
                    self.in_hmode_hint = true;
                    self.push_tokens(seq);
                    None
                } else {
                    let mut replay = Vec::new();
                    if let Some(ot) = opt {
                        replay.push(Token::new(
                            TokenKind::Char {
                                ch: '[',
                                cat: CatCode::Other,
                            },
                            span,
                        ));
                        replay.extend(ot);
                        replay.push(Token::new(
                            TokenKind::Char {
                                ch: ']',
                                cat: CatCode::Other,
                            },
                            span,
                        ));
                    }
                    let open_b = Token::new(
                        TokenKind::Char {
                            ch: '{',
                            cat: CatCode::BeginGroup,
                        },
                        span,
                    );
                    let close_b = Token::new(
                        TokenKind::Char {
                            ch: '}',
                            cat: CatCode::EndGroup,
                        },
                        span,
                    );
                    replay.push(open_b);
                    replay.extend(v_toks);
                    replay.push(close_b);
                    replay.push(open_b);
                    replay.extend(u_toks);
                    replay.push(close_b);
                    self.push_tokens(replay);
                    self.in_hmode_hint = true;
                    let formula = self.math_command_as_formula(cs_id, span);
                    Some(StomachCommand::InlineMath {
                        formula,
                        color_rgba: self.eqtb.color_rgba(),
                        span,
                    })
                }
            }
            PrimId::SiNum => {
                let _ = self.try_read_bracket_tokens();
                let v_toks = self.read_macro_arg();
                let raw_v = self.tokens_to_plain_text(&v_toks);
                let tex_s = Self::format_si_number_tex(&raw_v);
                self.push_scantokens_str(&tex_s, span);
                None
            }
            PrimId::SiUnit => {
                let _ = self.try_read_bracket_tokens();
                let u_toks = self.read_macro_arg();
                let s = self.format_si_unit_tokens(&u_toks);
                self.push_tokens(Self::str_to_other_tokens(&s, span));
                None
            }
            PrimId::SiQty => self.prim_si_qty(cs_id, span),
            PrimId::SiAng => {
                let _ = self.try_read_bracket_tokens();
                let a_toks = self.read_macro_arg();
                let s = Self::format_si_angle(&self.tokens_to_plain_text(&a_toks));
                self.push_tokens(Self::str_to_other_tokens(&s, span));
                None
            }
            PrimId::AlgCall => {
                let fn_toks = self.read_macro_arg();
                let fn_exp = self.expand_token_vec(fn_toks);
                let fn_name = self.tokens_to_plain_text(&fn_exp);
                let args_toks = self.read_macro_arg();
                let has_args = args_toks.iter().any(|t| {
                    !matches!(
                        t.kind,
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        }
                    )
                });
                let mut seq = Self::str_to_other_tokens(fn_name.trim(), span);
                if has_args {
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: '(',
                            cat: CatCode::Other,
                        },
                        span,
                    ));
                    seq.extend(args_toks);
                    seq.push(Token::new(
                        TokenKind::Char {
                            ch: ')',
                            cat: CatCode::Other,
                        },
                        span,
                    ));
                }
                self.push_tokens(seq);
                None
            }
            PrimId::TextSc => {
                let raw = self.read_macro_arg();
                let exp = self.expand_token_vec(raw);
                let txt = self.tokens_to_plain_text(&exp);
                if self.bound_prim_name(cs_id) == "MakeUppercase" {
                    self.push_tokens(Self::str_to_other_tokens(&txt.to_ascii_uppercase(), span));
                } else {
                    self.approximate(span, "\\textsc: uppercase instead of small capitals");
                    self.push_smallcaps_str(&txt, span);
                }
                None
            }
            PrimId::PhysicsMathMacro => {
                self.in_hmode_hint = true;
                let formula = self.math_command_as_formula(cs_id, span);
                Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::SwitchEm => {
                let cur = self.eqtb.font();
                let next_style = match cur.style {
                    FontStyle::Italic => FontStyle::Roman,
                    FontStyle::BoldItalic => FontStyle::Bold,
                    FontStyle::Bold => FontStyle::BoldItalic,
                    _ => FontStyle::Italic,
                };
                self.eqtb
                    .set_font(FontKey::styled(next_style, cur.size_sp), false);
                None
            }
            PrimId::SwitchFontMisc => {
                let name = self.bound_prim_name(cs_id);
                let cur = self.eqtb.font();
                if matches!(name, "sffamily" | "sf") {
                    let is_bold = matches!(cur.style, FontStyle::Bold | FontStyle::BoldItalic);
                    let fk = self.select_cmss_font(cur.size_sp, is_bold);
                    self.eqtb.set_font(fk, false);
                    return None;
                }
                let next_style = match name {
                    "upshape" => match cur.style {
                        FontStyle::BoldItalic | FontStyle::Bold => FontStyle::Bold,
                        _ => FontStyle::Roman,
                    },
                    "mdseries" => match cur.style {
                        FontStyle::BoldItalic | FontStyle::Italic => FontStyle::Italic,
                        _ => FontStyle::Roman,
                    },
                    _ => FontStyle::Roman,
                };
                self.eqtb
                    .set_font(FontKey::styled(next_style, cur.size_sp), false);
                None
            }
            PrimId::TextWrapPass => self.prim_text_wrap_pass(cs_id, span),
            PrimId::NewEnvironment => {
                let mode = match self.bound_prim_name(cs_id) {
                    "renewenvironment" => 1u8,
                    "provideenvironment" => 2u8,
                    _ => 0u8,
                };
                self.handle_newenvironment(mode);
                None
            }
            PrimId::NewCounter => {
                let name = self.bound_prim_name(cs_id).to_string();
                let _ = self.consume_optional_star();
                if name == "newcounter" {
                    let cname = self.read_braced_or_word_text();
                    let within = self
                        .try_read_bracket_tokens()
                        .map(|t| self.tokens_to_plain_text(&t));
                    let _ = self.ensure_latex_counter(cname.trim());
                    if let Some(w) = within {
                        let wt = w.trim();
                        if wt == "section" {
                            self.set_counter_within_section(cname.trim(), true);
                        } else if !wt.is_empty() {
                            self.approximate(span, "\\newcounter: reset-within ignored");
                        }
                    }
                } else {
                    let _ = self.try_read_bracket_tokens();
                    let c1 = self.read_braced_or_word_text();
                    let c2 = if name != "counterwithout" {
                        self.read_braced_or_word_text()
                    } else if self.peek_is_begin_group() {
                        self.read_braced_or_word_text()
                    } else {
                        String::from("section")
                    };
                    if c2.trim() == "section" {
                        self.set_counter_within_section(c1.trim(), name != "counterwithout");
                    } else {
                        let what = format!("\\{name}: ignored");
                        self.approximate(span, what);
                    }
                }
                None
            }
            PrimId::PrintCounter => {
                let kind = self.bound_prim_name(cs_id);
                let cname = self.read_braced_or_word_text();
                let val = self.read_latex_counter_value(cname.trim());
                let text = Self::format_counter_style(kind, val);
                self.push_tokens(Self::str_to_other_tokens(&text, span));
                None
            }
            PrimId::Xspace => {
                if let Some(next) = self.next_expanded_token() {
                    let no_space = match next.kind {
                        TokenKind::Char {
                            cat: CatCode::Space | CatCode::EndGroup,
                            ..
                        } => true,
                        TokenKind::Char { ch, .. } => matches!(
                            ch,
                            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | ')' | ']' | '}' | '-' | '/' | '~'
                        ),
                        _ => false,
                    };
                    self.back_input(next);
                    if !no_space {
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::Space {
                            font: self.eqtb.font(),
                            non_breaking: false,
                            span,
                        });
                    }
                }
                None
            }
            PrimId::LatexNoopZero => {
                let name = self.bound_prim_name(cs_id);
                match name {
                    "urlprefix" => {
                        self.in_hmode_hint = true;
                        self.push_tokens(Self::str_to_other_tokens("URL ", span));
                        return None;
                    }
                    "sloppy" => {
                        let em = self.fonts.em_quad(self.eqtb.font());
                        self.eqtb.set_count(CountReg::TOLERANCE, 9999, false);
                        self.eqtb.set_dimen(
                            DimenReg::EMERGENCY_STRETCH,
                            Scaled::from_sp(em.sp().saturating_mul(3)),
                            false,
                        );
                        self.eqtb
                            .set_dimen(DimenReg::HFUZZ, Scaled::from_pt_f64(0.5), false);
                        self.eqtb
                            .set_dimen(DimenReg::VFUZZ, Scaled::from_pt_f64(0.5), false);
                        return None;
                    }
                    "fussy" => {
                        self.eqtb.set_count(CountReg::TOLERANCE, 200, false);
                        self.eqtb
                            .set_dimen(DimenReg::EMERGENCY_STRETCH, Scaled::ZERO, false);
                        self.eqtb
                            .set_dimen(DimenReg::HFUZZ, Scaled::from_pt_f64(0.1), false);
                        self.eqtb
                            .set_dimen(DimenReg::VFUZZ, Scaled::from_pt_f64(0.1), false);
                        return None;
                    }
                    "strut" => {
                        let bs = self.eqtb.skip(SkipReg::BASELINESKIP).width;
                        let b = if bs.sp() > 0 {
                            bs
                        } else {
                            Scaled::from_pt_int(12)
                        };
                        let h = Scaled::from_sp(((b.sp() as i64) * 7 / 10) as i32);
                        let d = b - h;
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::InlineRule {
                            width: Scaled::ZERO,
                            height: h,
                            depth: d,
                            color_rgba: 0,
                            span,
                        });
                    }
                    "mathstrut" => {
                        let sz = self.eqtb.font().size_sp;
                        let h = Scaled::from_sp(((sz.sp() as i64) * 3 / 4) as i32);
                        let d = Scaled::from_sp(((sz.sp() as i64) / 4) as i32);
                        self.in_hmode_hint = true;
                        return Some(StomachCommand::InlineRule {
                            width: Scaled::ZERO,
                            height: h,
                            depth: d,
                            color_rgba: 0,
                            span,
                        });
                    }
                    "null" => {
                        self.in_hmode_hint = true;
                        self.push_scantokens_str("\\hbox{}", span);
                        return None;
                    }
                    "leavevmode" => {
                        self.in_hmode_hint = true;
                        return None;
                    }
                    "tableofcontents" => {
                        return self.handle_tableofcontents(span);
                    }
                    _ => {}
                }
                if self.handle_algo2e_global_style_cmd(name) {
                    return None;
                }
                // The rest have no visible effect here (defaults, IEEEtran/ulem switches) or are
                // approximations:
                let approx = match name {
                    "listoffigures" | "listoftables" => "list not generated",
                    "doublespacing" | "onehalfspacing" => "line spacing not changed",
                    "linenumbers" => "line numbers not printed",
                    "balance" | "flushend" => "last-page columns not balanced",
                    "frontmatter" | "mainmatter" | "backmatter" => "page numbering/clearing ignored",
                    "restoregeometry" => "ignored",
                    "ContinuedFloat" => "float counter still stepped",
                    _ => "",
                };
                if !approx.is_empty() {
                    let what = format!("\\{name}: {approx}");
                    self.approximate(span, what);
                }
                None
            }
            PrimId::LatexNoopOptOneArg => {
                let name = self.bound_prim_name(cs_id).to_string();
                let _ = self.consume_optional_star();
                let opt_toks = self.try_read_bracket_tokens();
                if matches!(name.as_str(), "linebreak" | "nolinebreak") {
                    let level = opt_toks
                        .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<i32>().ok())
                        .unwrap_or(4);
                    let mag = match level {
                        0 => 0,
                        1 => 51,
                        2 => 151,
                        3 => 301,
                        _ => 10_000,
                    };
                    let penalty = if name == "linebreak" { -mag } else { mag };
                    return Some(StomachCommand::HPenalty { penalty });
                }
                let mut raw_arg_toks: Vec<Token> = Vec::new();
                let mut arg = String::new();
                if !matches!(
                    name.as_str(),
                    "allowdisplaybreaks" | "displaybreak" | "nopagebreak"
                ) {
                    raw_arg_toks = self.read_macro_arg();
                    arg = self.tokens_to_plain_text(&raw_arg_toks).trim().to_string();
                }
                if name == "RestyleAlgo" {
                    self.apply_restyle_algo(&arg);
                    return None;
                }
                if name == "captionsetup" {
                    let scope = opt_toks
                        .as_ref()
                        .map(|t| self.tokens_to_plain_text(t).trim().to_ascii_lowercase())
                        .unwrap_or_default();
                    if scope.is_empty() || scope == "figure" || scope == "table" {
                        let raw_s = self.tokens_to_serialized_tex(&raw_arg_toks);
                        let global = !self.in_document || self.eqtb.group_level() == 0;
                        self.apply_caption_options(&raw_s, global);
                        return None;
                    }
                }
                if matches!(name.as_str(), "pagestyle" | "pagenumbering")
                    && !self.in_local_pkg_or_cls()
                {
                    let mut flags = self.eqtb.count(CountReg::CAPTION_PAGESTYLE_FLAGS);
                    if name == "pagestyle" {
                        match arg.to_ascii_lowercase().as_str() {
                            "empty" => {
                                flags = (flags | CountReg::PS_FLAG_EXPLICIT_EMPTY)
                                    & !CountReg::PS_FLAG_EXPLICIT_NONEMPTY;
                                self.eqtb.set_count(
                                    CountReg::CAPTION_PAGESTYLE_FLAGS,
                                    flags,
                                    true,
                                );
                                return None;
                            }
                            "plain" | "headings" | "myheadings" | "fancy" => {
                                flags = (flags | CountReg::PS_FLAG_EXPLICIT_NONEMPTY)
                                    & !CountReg::PS_FLAG_EXPLICIT_EMPTY;
                                self.eqtb.set_count(
                                    CountReg::CAPTION_PAGESTYLE_FLAGS,
                                    flags,
                                    true,
                                );
                            }
                            _ => {}
                        }
                    } else {
                        flags = (flags | CountReg::PS_FLAG_EXPLICIT_NONEMPTY)
                            & !CountReg::PS_FLAG_EXPLICIT_EMPTY;
                        self.eqtb
                            .set_count(CountReg::CAPTION_PAGESTYLE_FLAGS, flags, true);
                    }
                }
                if matches!(name.as_str(), "rhead" | "chead" | "shorttitle")
                    && self.conf_cls_kind() == 21
                {
                    let raw_s = self.tokens_to_serialized_tex(&raw_arg_toks);
                    self.set_arxiv_running_header_from_tex(&raw_s, name == "rhead", span);
                    return None;
                }
                if matches!(name.as_str(), "headeright" | "undertitle")
                    && self.conf_cls_kind() == 21
                {
                    return None;
                }
                // Legitimately invisible: \nocite (the .bbl lists the entries),
                // \DeclareGraphicsExtensions, TikZ/pgfplots style sets (pictures are approximated
                // where drawn), \selectlanguage{english}.
                let approx = match name.as_str() {
                    "pagestyle" | "thispagestyle" if arg != "plain" => "page style ignored",
                    "pagenumbering" if arg != "arabic" => "numbering style ignored",
                    "fancyhf" | "fancyhead" | "fancyfoot" | "lhead" | "chead" | "rhead"
                    | "lfoot" | "cfoot" | "rfoot" | "markright" => "running header/footer dropped",
                    "captionsetup" | "subcaptionsetup" => "caption format ignored",
                    "setlist" => "list layout ignored",
                    "setstretch" if arg != "1" => "line spacing not changed",
                    "todo" => "note dropped",
                    "allowdisplaybreaks" | "displaybreak" => "display page breaks not allowed",
                    "enlargethispage" => "page not enlarged",
                    "floatstyle" | "restylefloat" => "float style ignored",
                    "urlstyle" => "URL font not changed",
                    "mathtoolsset" => "settings ignored",
                    "selectlanguage" if !arg.contains("english") => "language not switched",
                    _ => "",
                };
                if !approx.is_empty() {
                    let what = format!("\\{name}: {approx}");
                    self.approximate(span, what);
                }
                None
            }
            PrimId::LatexNoopTwoArgs => {
                let name = self.bound_prim_name(cs_id).to_string();
                let _ = self.consume_optional_star();
                let first = self.read_macro_arg();
                let opt1 = self.try_read_bracket_tokens();
                let opt2 = self.try_read_bracket_tokens();
                let second = self.read_macro_arg();
                if name == "newcolumntype" {
                    let col_s = self.tokens_to_plain_text(&first);
                    if let Some(col_ch) = col_s.trim().chars().next() {
                        let nargs = opt1
                            .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<u8>().ok())
                            .unwrap_or(0);
                        let opt_def = opt2.map(|t| self.tokens_to_serialized_tex(&t));
                        let spec_body = self.tokens_to_serialized_tex(&second);
                        self.register_custom_columntype(col_ch, nargs, opt_def, &spec_body);
                    }
                    return None;
                }
                if name == "addcontentsline" {
                    return self.handle_addcontentsline(first, second, span);
                }
                if matches!(
                    name.as_str(),
                    "DeclareGraphicsRule" | "newfloat" | "crefname" | "Crefname"
                ) {
                    let _ = self.read_macro_arg();
                    if name == "newfloat" {
                        let _ = self.try_read_bracket_tokens();
                    }
                }
                // Invisible: \PassOptionsTo*, \DeclareGraphicsRule, \addcontentsline (no ToC).
                let approx = match name.as_str() {
                    "foreignlanguage" if !second.is_empty() => "text dropped",
                    "crefname" | "Crefname" => "reference name ignored",
                    "markboth" => "running header dropped",
                    "newfloat" => "float type not defined",
                    n if n.starts_with("SetKw") => "algorithm2e keyword not defined",
                    _ => "",
                };
                if !approx.is_empty() {
                    let what = format!("\\{name}: {approx}");
                    self.approximate(span, what);
                }
                None
            }
            PrimId::LatexBoxCmd => self.handle_latex_box_cmd(cs_id, span),
            PrimId::AuthorMeta => self.handle_author_meta_cmd(cs_id, span),
            PrimId::MultiRow => {
                let name = self.bound_prim_name(cs_id);
                if name == "makecell" {
                    let _ = self.consume_optional_star();
                    let _ = self.try_read_bracket_tokens();
                    let body = self.read_macro_arg();
                    self.push_tokens(body);
                } else if name == "multicolumn" {
                    let _n = self.read_macro_arg();
                    let _align = self.read_macro_arg();
                    let body = self.read_macro_arg();
                    self.approximate(span, "\\multicolumn: outside an alignment, set as text");
                    self.push_tokens(body);
                } else {
                    self.prim_multi_row(span);
                }
                None
            }
            PrimId::SubFloat => self.prim_sub_float(cs_id, span),
            PrimId::EpsFig => {
                // `\epsfig{file=foo.eps,width=3in}` / `\psfig{figure=foo.eps,width=3in}`
                let spec = self.read_braced_or_word_text();
                let mut file_name = String::new();
                let mut rest_opts = Vec::new();
                for kv in spec.split(',') {
                    let trimmed = kv.trim();
                    if let Some((k, v)) = trimmed.split_once('=') {
                        let kt = k.trim();
                        if matches!(kt, "file" | "figure") {
                            file_name = v.trim().to_string();
                        } else {
                            rest_opts.push(trimmed.to_string());
                        }
                    }
                }
                if file_name.is_empty() {
                    return None;
                }
                self.in_hmode_hint = true;
                Some(self.build_includegraphics_cmd(&rest_opts.join(","), &file_name, span))
            }
            PrimId::DeclarePairedDelimiter => self.prim_declare_paired_delimiter(cs_id, span),
            PrimId::IeeeParStart => {
                let first = self.read_macro_arg();
                let second = self.read_macro_arg();
                let mut seq = Vec::with_capacity(first.len() + second.len() + 4);
                seq.extend(self.tokenize_tex_snippet("\\noindent\\textbf{", span));
                seq.extend(first);
                seq.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                seq.extend(second);
                self.push_tokens(seq);
                None
            }
            PrimId::NewLength => self.handle_newlength(),
            PrimId::TextSuperSub => {
                let is_sub = self.bound_prim_name(cs_id) == "textsubscript";
                let body = self.read_macro_arg();
                let txt = self.tokens_to_plain_text(&body);
                let op = if is_sub { '_' } else { '^' };
                self.in_hmode_hint = true;
                self.push_scantokens_str(&format!("${op}{{\\mathrm{{{txt}}}}}$"), span);
                None
            }
            PrimId::LatexFootnoteMark => {
                let name = self.bound_prim_name(cs_id);
                let num_opt = self
                    .try_read_bracket_tokens()
                    .and_then(|t| self.tokens_to_plain_text(&t).trim().parse::<i32>().ok());
                if name == "footnotemark" {
                    let n = match num_opt {
                        Some(v) => v,
                        None => {
                            let v = self.eqtb.count(CountReg::FOOTNOTE_NO) + 1;
                            self.eqtb.set_count(CountReg::FOOTNOTE_NO, v, true);
                            v
                        }
                    };
                    let mk = self.format_current_footnote_marker(n);
                    let sup_snip = format!("\\raise 0.75ex\\hbox{{{{\\normalfont\\scriptsize {mk}}}}}");
                    self.in_hmode_hint = true;
                    self.push_scantokens_str(&sup_snip, span);
                    None
                } else {
                    let body = self.read_macro_arg();
                    let txt = self.tokens_to_plain_text(&body);
                    let marker = match num_opt {
                        Some(v) if v > 0 => self.format_current_footnote_marker(v),
                        Some(_) => String::new(),
                        None => {
                            let cur_n = self.eqtb.count(CountReg::FOOTNOTE_NO);
                            if cur_n > 0 {
                                self.format_current_footnote_marker(cur_n)
                            } else {
                                String::new()
                            }
                        }
                    };
                    let fn_sz = Scaled::from_pt_f64((self.base_font_pt - 2.0).clamp(7.5, 10.0));
                    let rich = self.eval_tokens_to_inlines(body, fn_sz, false, span);
                    Some(StomachCommand::Footnote {
                        marker,
                        inline_superscript: false,
                        text: txt,
                        rich,
                        font_size: fn_sz,
                        span,
                    })
                }
            }
            PrimId::GeometryCmd => self.prim_geometry_cmd(),
            PrimId::NativeMathCmd => {
                self.in_hmode_hint = true;
                let formula = self.math_command_as_formula(cs_id, span);
                Some(StomachCommand::InlineMath {
                    formula,
                    color_rgba: self.eqtb.color_rgba(),
                    span,
                })
            }
            PrimId::NewIf => {
                if let Some(tok) = self.next_raw_token() {
                    if let Some(if_id) = self.token_to_definable_cs(tok) {
                        let full = self.interner.resolve(if_id).to_string();
                        self.eqtb.set_cs(
                            if_id,
                            CsBinding::Primitive(PrimId::IfFalse as u16),
                            false,
                        );
                        let stem = full.strip_prefix("if").unwrap_or(&full);
                        self.define_simple_macro(
                            &format!("{stem}true"),
                            0,
                            &format!("\\let\\{full}\\iftrue"),
                            span,
                        );
                        self.define_simple_macro(
                            &format!("{stem}false"),
                            0,
                            &format!("\\let\\{full}\\iffalse"),
                            span,
                        );
                    }
                }
                None
            }
            PrimId::AtIfUndefined => {
                let cname = self.read_braced_or_word_text();
                let true_toks = self.read_macro_arg();
                let false_toks = self.read_macro_arg();
                let is_undef = match self.interner.lookup(cname.trim()) {
                    None => true,
                    Some(cid) => match self.eqtb.cs(cid) {
                        CsBinding::Undefined => true,
                        CsBinding::Primitive(pv) => PrimId::from_u16(pv) == Some(PrimId::Relax),
                        _ => false,
                    },
                };
                self.push_tokens(if is_undef { true_toks } else { false_toks });
                None
            }
            PrimId::AtBeginDocument => {
                let name = self.bound_prim_name(cs_id);
                let toks = self.read_macro_arg();
                if name == "AtBeginDocument" {
                    if self.in_document {
                        self.push_tokens(toks);
                    } else {
                        let mut hook_toks = toks;
                        let sf_id = self.interner.intern("selectfont");
                        hook_toks.push(Token::new(TokenKind::ControlSeq(sf_id), span));
                        self.at_begin_document_hooks.push(hook_toks);
                    }
                } else if matches!(name, "AtEndOfClass" | "AtEndOfPackage") {
                    self.push_tokens(toks);
                }
                None
            }
            PrimId::IfthenCmd => self.prim_ifthen_cmd(cs_id, span),
            PrimId::NfssFontCmd => self.prim_nfss_font_cmd(cs_id, span),
            PrimId::Algo2eBlock => self.prim_algo2e_block(cs_id, span),
            PrimId::Algo2eKw => self.prim_algo2e_kw(cs_id, span),
            PrimId::Algo2eDef => self.prim_algo2e_def(cs_id, span),
            PrimId::AlgNewCommand => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "algnewcommand" | "algrenewcommand" => {
                        let _ = self.try_read_bracket_tokens();
                        let target_prim = if name == "algrenewcommand" {
                            "renewcommand"
                        } else {
                            "providecommand"
                        };
                        let newcmd_id = self.interner.intern(target_prim);
                        return self.dispatch_primitive(PrimId::NewCommand, newcmd_id, span);
                    }
                    "algrenewcomment" => {
                        let _ = self.read_macro_arg();
                        self.approximate(span, "\\algrenewcomment: comment format ignored");
                    }
                    "BState" | "Statex" => {
                        self.push_tex_snippet("\\par\\noindent ", span);
                    }
                    "floatname" => {
                        let ftype = self.read_braced_or_word_text();
                        let fname = self.read_braced_or_word_text();
                        let clean_type = ftype.trim();
                        if !clean_type.is_empty() {
                            let macro_cs = self.interner.intern(&format!("fname@{clean_type}"));
                            let mid = self.macros.alloc(MacroDef {
                                name: macro_cs,
                                param_count: 0,
                                prefix_tokens: Vec::new(),
                                param_delimiters: Vec::new(),
                                optional_default: None,
                                long: false,
                                outer: false,
                                protected: false,
                                body: Self::str_to_other_tokens(fname.trim(), span),
                            });
                            // Local (`false`) matching `float.sty`'s `\@namedef{fname@#1}{#2}`!
                            self.eqtb.set_cs(macro_cs, CsBinding::Macro(mid), false);
                        }
                    }
                    _ => {}
                }
                None
            }
            PrimId::IncludePdf => self.prim_include_pdf(span),
            PrimId::ConferenceMeta => self.prim_conference_meta(cs_id, span),
            PrimId::JournalMeta => self.prim_journal_meta(cs_id, span),
            PrimId::BibMeta => self.prim_bib_meta(cs_id, span),
            PrimId::AcronymCmd => self.prim_acronym_cmd(cs_id, span),
            PrimId::TableColorCmd => {
                let name = self.bound_prim_name(cs_id).to_string();
                match name.as_str() {
                    "arraybackslash" => {}
                    "hdotsfor" => {
                        let _ = self.try_read_bracket_tokens();
                        let ncols = self.read_braced_or_word_text();
                        let n = ncols.trim().parse::<usize>().unwrap_or(1).max(1);
                        let toks = self.tokenize_tex_snippet(
                            &format!("\\multicolumn{{{n}}}{{c}}{{\\ldots}}"),
                            span,
                        );
                        self.push_tokens(toks);
                    }
                    _ => {
                        let _ = self.try_read_bracket_tokens();
                        let _ = self.read_macro_arg();
                        let what = format!("\\{name}: table colour/rule dropped");
                        self.approximate(span, what);
                    }
                }
                None
            }
            PrimId::PictureCmd => self.prim_picture_cmd(cs_id, span),
            PrimId::CenterDecl => self.prim_center_decl(cs_id, span),
            PrimId::QedCmd => self.prim_qed_cmd(cs_id, span),
            PrimId::AllocReg => self.handle_alloc_reg(cs_id),
            PrimId::PlainGlueBreak => self.handle_plain_glue_break(cs_id, span),
            PrimId::EtoolboxExpand => {
                let toks = self.eval_etoolbox_expand(cs_id, span);
                self.push_tokens(toks);
                None
            }
            PrimId::EtoolboxStmt => self.handle_etoolbox_stmt(cs_id, span),
            PrimId::TikzStandaloneCmd => self.handle_tikz_standalone_cmd(cs_id, span),
            PrimId::Wave3MetaCmd => self.handle_wave3_meta_cmd(cs_id, span),
            PrimId::Wave3MetaCmd2 => self.handle_wave3_meta_cmd2(cs_id, span),
            PrimId::Wave3TheoremCmd => self.handle_wave3_theorem_cmd(cs_id, span),
            PrimId::Wave3TableCaptionCmd => self.handle_wave3_table_caption_cmd(cs_id, span),
            PrimId::Wave3FontTextCmd => self.handle_wave3_font_text_cmd(cs_id, span),
            PrimId::Wave3ListCmd => self.handle_wave3_list_cmd(cs_id, span),
            PrimId::Wave3AlgoCmd => self.handle_wave3_algo_cmd(cs_id, span),
            PrimId::Wave3PkgMacroCmd => self.handle_wave3_pkg_macro_cmd(cs_id, span),
            PrimId::Wave3BibAstroCmd => self.handle_wave3_bib_astro_cmd(cs_id, span),
            PrimId::Wave3PolishCmd | PrimId::Wave3PolishCmd2 => {
                self.handle_wave3_polish_cmd(cs_id, span)
            }
            PrimId::Wave4KernelCmd => self.handle_wave4_kernel_cmd(cs_id, span),
            PrimId::Wave4StringLoopCmd => self.handle_wave4_string_loop_cmd(cs_id, span),
            PrimId::Wave4ChemRefLinkCmd => self.handle_wave4_chem_ref_link_cmd(cs_id, span),
            PrimId::Wave4ImsartBibCmd => self.handle_wave4_imsart_bib_cmd(cs_id, span),
            PrimId::Wave4AcmApaciteCmd => self.handle_wave4_acm_apacite_cmd(cs_id, span),
            PrimId::Wave4AstroClassPlotCmd => self.handle_wave4_astro_class_plot_cmd(cs_id, span),
            PrimId::Wave4MiscPkgCmd | PrimId::Wave4MiscPkgCmd2 => {
                self.handle_wave4_misc_pkg_cmd(cs_id, span)
            }
            PrimId::LocalPkgCmd => self.handle_local_pkg_cmd(cs_id, span),
            _ => None,
        }
    }
}
