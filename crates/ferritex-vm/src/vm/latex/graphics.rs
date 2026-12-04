//! `\includegraphics`, `\includepdf`, image lookup and measurement, TikZ glue, `picture`.

use ferritex_core::{inspect_graphic_page_bytes, ArrowKind, DashStyle, ImageCrop, VectorOp};

use crate::vm::*;

impl<'a> TexVm<'a> {
    /// `dispatch_primitive` for `PrimId::GraphicsPath`.
    pub(in crate::vm) fn prim_graphics_path(&mut self) -> Option<StomachCommand> {
        let raw = self.read_macro_arg();
        let mut cur_dir = String::new();
        for t in raw {
            match t.kind {
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => cur_dir.clear(),
                TokenKind::Char {
                    cat: CatCode::EndGroup,
                    ..
                } => {
                    let clean = cur_dir.trim().to_string();
                    if !clean.is_empty() {
                        if !self.graphics_paths.contains(&clean) {
                            self.graphics_paths.push(clean.clone());
                        }
                        let stripped = clean.trim_start_matches("./").to_string();
                        if !stripped.is_empty() && !self.graphics_paths.contains(&stripped) {
                            self.graphics_paths.push(stripped);
                        }
                    }
                    cur_dir.clear();
                }
                TokenKind::Char { ch, .. } => cur_dir.push(ch),
                _ => {}
            }
        }
        None
    }

    pub(in crate::vm) fn eval_dimen_expr(&mut self, raw: &str) -> Scaled {
        let s = raw.trim();
        if s.is_empty() {
            return Scaled::ZERO;
        }
        let expr = if s.contains("\\dimexpr") {
            format!("{s}\\relax ")
        } else {
            format!("\\dimexpr {s}\\relax ")
        };
        let saved_stack = core::mem::take(&mut self.input_stack);
        let saved_diags = self.diagnostics.len();
        let saved_approx = self.approximation_count;
        self.push_frame(InputFrame::from_snippet(Arc::from(expr.as_bytes()), 1));
        let val = self.read_stream_dimen();
        let had_err = self.diagnostics.len() > saved_diags;
        if had_err {
            self.diagnostics.truncate(saved_diags);
            self.approximation_count = saved_approx;
        }
        self.input_stack = saved_stack;
        if !had_err && val != Scaled::ZERO {
            return val;
        }
        self.parse_dimen_from_str(s)
    }

    pub(in crate::vm) fn begin_transform_hbox(
        &mut self,
        tspec: BoxTransformSpec,
        body: Vec<Token>,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        if self.guard.stop.is_some() {
            return None;
        }
        self.open_group();
        if self.guard.stop.is_some() {
            return None;
        }
        // `\scalebox` and `\resizebox` begin with `\leavevmode` (`graphicx.sty`), entering
        // horizontal mode so surrounding `\centering` and inline text flow naturally.
        self.in_hmode_hint = true;
        self.box_nest.push(OpenBox {
            level: self.eqtb.group_level(),
            kind: BoxKind::H,
            context: BoxContext::Append,
            outer_hmode: true,
            span,
        });
        let mut wrapped = body;
        wrapped.push(Token::new(
            TokenKind::Char {
                ch: '}',
                cat: CatCode::EndGroup,
            },
            span,
        ));
        self.push_tokens(wrapped);
        Some(StomachCommand::BeginBox {
            kind: BoxKind::H,
            spec: BoxSpec::Transform(tspec),
            span,
        })
    }

    /// `dispatch_primitive` for `PrimId::ScaleBox`.
    pub(in crate::vm) fn prim_scale_box(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let sx_toks = self.read_macro_arg();
        let sx_exp = self.expand_token_vec(sx_toks);
        let sx_s = self.tokens_to_plain_text(&sx_exp);
        let sy_opt = self.try_read_bracket_tokens().map(|t| {
            let exp = self.expand_token_vec(t);
            self.tokens_to_plain_text(&exp)
        });
        let body = self.read_macro_arg();
        let sx = sx_s.trim().parse::<f64>().unwrap_or(1.0);
        let sy = sy_opt
            .as_deref()
            .and_then(|s| s.trim().parse::<f64>().ok())
            .unwrap_or(sx);
        let sx_micro = (sx * 1_000_000.0).round() as i64;
        let sy_micro = (sy * 1_000_000.0).round() as i64;
        self.begin_transform_hbox(BoxTransformSpec::Scale { sx_micro, sy_micro }, body, span)
    }

    /// `dispatch_primitive` for `PrimId::ResizeBox`.
    pub(in crate::vm) fn prim_resize_box(&mut self, cs_id: CsId, span: SourceSpan) -> Option<StomachCommand> {
        let is_adjustbox = self.bound_prim_name(cs_id) == "adjustbox";
        let totalheight = self.consume_optional_star();
        if is_adjustbox {
            let _ = self.try_read_bracket_tokens();
            let kv_toks = self.read_macro_arg();
            let kv_exp = self.expand_token_vec(kv_toks);
            let kv_s = self.tokens_to_serialized_tex(&kv_exp);
            let body = self.read_macro_arg();
            let mut req_w: Option<Scaled> = None;
            let mut req_h: Option<Scaled> = None;
            let mut max_only = false;
            let mut use_total_h = false;
            let mut scale_opt: Option<f64> = None;
            for item in Self::split_graphicx_kv_items(&kv_s) {
                if let Some((k, v)) = item.split_once('=') {
                    let kt = k.trim();
                    let vt = Self::strip_outer_braces(v);
                    match kt {
                        "width" => {
                            if vt != "!" {
                                req_w = Some(self.eval_dimen_expr(vt));
                            }
                            max_only = false;
                        }
                        "max width" => {
                            req_w = Some(self.eval_dimen_expr(vt));
                            max_only = true;
                        }
                        "height" => {
                            if vt != "!" {
                                req_h = Some(self.eval_dimen_expr(vt));
                            }
                        }
                        "totalheight" => {
                            if vt != "!" {
                                req_h = Some(self.eval_dimen_expr(vt));
                                use_total_h = true;
                            }
                        }
                        "max totalheight" | "max height" => {
                            req_h = Some(self.eval_dimen_expr(vt));
                            use_total_h = kt == "max totalheight";
                            max_only = true;
                        }
                        "scale" => {
                            scale_opt = vt.parse::<f64>().ok();
                        }
                        _ => {}
                    }
                }
            }
            if let Some(sc) = scale_opt {
                let m = (sc * 1_000_000.0).round() as i64;
                return self.begin_transform_hbox(
                    BoxTransformSpec::Scale {
                        sx_micro: m,
                        sy_micro: m,
                    },
                    body,
                    span,
                );
            }
            if req_w.is_some() || req_h.is_some() {
                return self.begin_transform_hbox(
                    BoxTransformSpec::Resize {
                        width: req_w,
                        height: req_h,
                        totalheight: use_total_h,
                        max_only,
                    },
                    body,
                    span,
                );
            }
            self.push_tokens(body);
            return None;
        }
        let w_toks = self.read_macro_arg();
        let w_exp = self.expand_token_vec(w_toks);
        let w_s = self.tokens_to_serialized_tex(&w_exp);
        let h_toks = self.read_macro_arg();
        let h_exp = self.expand_token_vec(h_toks);
        let h_s = self.tokens_to_serialized_tex(&h_exp);
        let body = self.read_macro_arg();
        let width = if w_s.trim() == "!" {
            None
        } else {
            Some(self.eval_dimen_expr(&w_s))
        };
        let height = if h_s.trim() == "!" {
            None
        } else {
            Some(self.eval_dimen_expr(&h_s))
        };
        self.begin_transform_hbox(
            BoxTransformSpec::Resize {
                width,
                height,
                totalheight,
                max_only: false,
            },
            body,
            span,
        )
    }

    /// `dispatch_primitive` for `PrimId::TikzInline`.
    pub(in crate::vm) fn prim_tikz_inline(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let pic_opts = self
            .try_read_bracket_tokens()
            .map(|t| self.tokens_to_serialized_tex(&t));
        let mut stmt_toks = Vec::new();
        let mut skipped = Vec::new();
        let mut opened_brace = false;
        while let Some(t) = self.next_raw_token() {
            match t.kind {
                TokenKind::Char {
                    cat: CatCode::Space,
                    ..
                } => skipped.push(t),
                TokenKind::Char {
                    cat: CatCode::BeginGroup,
                    ..
                } => {
                    opened_brace = true;
                    stmt_toks = self.read_balanced_group_already_opened();
                    break;
                }
                _ => {
                    skipped.push(t);
                    self.push_tokens(skipped);
                    break;
                }
            }
        }
        if !opened_brace {
            let mut depth = 0i32;
            while let Some(t) = self.next_raw_token() {
                match t.kind {
                    TokenKind::Char {
                        cat: CatCode::BeginGroup,
                        ..
                    } => depth += 1,
                    TokenKind::Char {
                        cat: CatCode::EndGroup,
                        ..
                    } => depth = (depth - 1).max(0),
                    TokenKind::Char { ch: ';', .. } if depth == 0 => {
                        stmt_toks.push(t);
                        break;
                    }
                    _ => {}
                }
                stmt_toks.push(t);
            }
        }
        let body_str = self.tokens_to_serialized_tex(&stmt_toks);
        self.in_hmode_hint = true;
        Some(self.build_tikz_stomach_command(pic_opts.as_deref(), &body_str, span))
    }

    /// `dispatch_primitive` for `PrimId::IncludePdf`.
    pub(in crate::vm) fn prim_include_pdf(&mut self, span: SourceSpan) -> Option<StomachCommand> {
        let local_opt = self
            .try_read_bracket_tokens()
            .map(|t| self.tokens_to_serialized_tex(&t))
            .unwrap_or_default();
        let global_opt = self
            .interner
            .lookup("__ftx_incpdf_opts")
            .and_then(|id| match self.eqtb.cs(id) {
                CsBinding::Macro(mid) => {
                    Some(self.tokens_to_serialized_tex(&self.macros.get(mid).body))
                }
                _ => None,
            })
            .unwrap_or_default();
        let opt_s = if global_opt.is_empty() {
            local_opt
        } else if local_opt.is_empty() {
            global_opt
        } else {
            format!("{global_opt},{local_opt}")
        };
        let raw_file = self.read_braced_or_word_text();
        if let Some((resolved_path, _, _, raw_total)) = self.try_resolve_graphic(&raw_file)
        {
            let total_pages = if raw_total <= 1
                && resolved_path.to_ascii_lowercase().ends_with(".pdf")
            {
                self.estimate_pdf_total_pages(&resolved_path, raw_total)
            } else {
                raw_total
            };
            let pages = Self::parse_includepdf_pages(&opt_s, total_pages);
            if pages.len() <= 1 {
                self.in_hmode_hint = true;
                let p = pages.first().copied().unwrap_or(1);
                let spec = format!("width=\\textwidth,page={p}");
                return Some(self.build_includegraphics_cmd(&spec, &raw_file, span));
            }
            let clean_file = raw_file.trim();
            let mut snippet = String::new();
            for p in pages {
                snippet.push_str(&format!(
                    "\\clearpage\\noindent\\includegraphics[width=\\textwidth,page={p}]{{{clean_file}}}\\clearpage"
                ));
            }
            self.push_tex_snippet(&snippet, span);
            return None;
        }
        self.report(
            Severity::Warning,
            span,
            format!(
                "PDF file `{}' for \\includepdf not found; skipped",
                raw_file.trim()
            ),
        );
        None
    }

    pub(in crate::vm) fn current_unitlength(&self) -> Scaled {
        if let Some(id) = self.interner.lookup("unitlength") {
            match self.eqtb.cs(id) {
                CsBinding::DimenDef(reg) => {
                    let d = self.eqtb.dimen(reg as usize);
                    if d != Scaled::ZERO {
                        return d;
                    }
                }
                CsBinding::SkipDef(reg) => {
                    let d = self.eqtb.skip(reg as usize).width;
                    if d != Scaled::ZERO {
                        return d;
                    }
                }
                _ => {}
            }
        }
        Scaled::ONE_PT
    }

    fn current_picture_line_width(&self) -> Scaled {
        self.interner
            .lookup("__ftx_pic_lw")
            .and_then(|id| match self.eqtb.cs(id) {
                CsBinding::Macro(mid) => self
                    .tokens_to_plain_text(&self.macros.get(mid).body)
                    .trim()
                    .parse::<i32>()
                    .ok()
                    .map(Scaled::from_sp),
                _ => None,
            })
            .unwrap_or_else(|| Scaled::from_pt_f64(0.4))
    }

    fn set_picture_line_width(&mut self, lw: Scaled, span: SourceSpan) {
        self.define_simple_macro("__ftx_pic_lw", 0, &lw.sp().max(1).to_string(), span);
    }

    fn emit_picture_zero_box_op(&mut self, op: VectorOp, tag: &str, span: SourceSpan) -> StomachCommand {
        self.in_hmode_hint = true;
        let memo_key = det_hash128(&("picture_op", tag, &op));
        StomachCommand::TikzDiagram {
            diagram: CompiledTikzDiagram {
                width: Scaled::ZERO,
                height: Scaled::ZERO,
                ops: vec![op],
                labels: Vec::new(),
            },
            evaluated_labels: Vec::new(),
            memo_key,
            span,
        }
    }

    /// `dispatch_primitive` for `PrimId::PictureCmd`.
    pub(in crate::vm) fn prim_picture_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "put" => {
                let u = self.current_unitlength();
                let (x_sp, y_sp) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                let body = self.read_macro_arg();
                let shift_cmd = if y_sp >= 0 {
                    format!("\\raise {y_sp}sp")
                } else {
                    format!("\\lower {}sp", -y_sp)
                };
                let mut seq = self.tokenize_tex_snippet(
                    &format!("{shift_cmd}\\hbox to 0pt{{\\kern {x_sp}sp "),
                    span,
                );
                seq.extend(body);
                seq.extend(self.tokenize_tex_snippet("\\hss}\\ignorespaces ", span));
                self.in_hmode_hint = true;
                self.push_tokens(seq);
            }
            "multiput" => {
                let u = self.current_unitlength();
                let (x0_sp, y0_sp) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                let (dx_sp, dy_sp) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                let n_s = self.read_braced_or_word_text();
                let n = n_s.trim().parse::<i32>().unwrap_or(0).clamp(0, 1000);
                let body = self.read_macro_arg();
                let mut seq = Vec::with_capacity((body.len() + 16) * (n.max(1) as usize));
                for k in 0..n {
                    let xk = x0_sp.saturating_add(dx_sp.saturating_mul(k));
                    let yk = y0_sp.saturating_add(dy_sp.saturating_mul(k));
                    let shift_cmd = if yk >= 0 {
                        format!("\\raise {yk}sp")
                    } else {
                        format!("\\lower {}sp", -yk)
                    };
                    seq.extend(self.tokenize_tex_snippet(
                        &format!("{shift_cmd}\\hbox to 0pt{{\\kern {xk}sp "),
                        span,
                    ));
                    seq.extend(body.iter().copied());
                    seq.extend(self.tokenize_tex_snippet("\\hss}", span));
                }
                seq.extend(self.tokenize_tex_snippet("\\ignorespaces ", span));
                self.in_hmode_hint = true;
                self.push_tokens(seq);
            }
            "linethickness" => {
                let raw = self.read_macro_arg();
                let exp = self.expand_token_vec(raw);
                let lw = self.parse_dimen_from_str(&self.tokens_to_serialized_tex(&exp));
                if lw > Scaled::ZERO {
                    self.set_picture_line_width(lw, span);
                }
            }
            "thinlines" => {
                self.set_picture_line_width(Scaled::from_pt_f64(0.4), span);
            }
            "thicklines" => {
                self.set_picture_line_width(Scaled::from_pt_f64(0.8), span);
            }
            "oval" => {
                let u = self.current_unitlength();
                let (w_raw, h_raw) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                let part = self
                    .try_read_bracket_tokens()
                    .map(|t| self.tokens_to_plain_text(&t).trim().to_string())
                    .unwrap_or_default();
                let w_sp = w_raw.abs();
                let h_sp = h_raw.abs();
                let hw = w_sp / 2;
                let hh = h_sp / 2;
                let lw = self.current_picture_line_width();
                let color = self.eqtb.color_rgba();
                if part.is_empty() {
                    let r = hw.min(hh).min(Scaled::from_pt_int(10).sp());
                    let op = VectorOp::Rect {
                        x: Scaled::from_sp(-hw),
                        y: Scaled::from_sp(-hh),
                        width: Scaled::from_sp(w_sp),
                        height: Scaled::from_sp(h_sp),
                        corner_radius: Scaled::from_sp(r),
                        stroke_rgba: Some(color),
                        fill_rgba: None,
                        line_width: lw,
                        dash: DashStyle::Solid,
                    };
                    return Some(self.emit_picture_zero_box_op(op, "oval", span));
                }
                let pts: Vec<(Scaled, Scaled)> = match part.as_str() {
                    "t" => vec![
                        (Scaled::from_sp(-hw), Scaled::ZERO),
                        (Scaled::from_sp(-hw), Scaled::from_sp(-hh)),
                        (Scaled::from_sp(hw), Scaled::from_sp(-hh)),
                        (Scaled::from_sp(hw), Scaled::ZERO),
                    ],
                    "b" => vec![
                        (Scaled::from_sp(-hw), Scaled::ZERO),
                        (Scaled::from_sp(-hw), Scaled::from_sp(hh)),
                        (Scaled::from_sp(hw), Scaled::from_sp(hh)),
                        (Scaled::from_sp(hw), Scaled::ZERO),
                    ],
                    "l" => vec![
                        (Scaled::ZERO, Scaled::from_sp(-hh)),
                        (Scaled::from_sp(-hw), Scaled::from_sp(-hh)),
                        (Scaled::from_sp(-hw), Scaled::from_sp(hh)),
                        (Scaled::ZERO, Scaled::from_sp(hh)),
                    ],
                    "r" => vec![
                        (Scaled::ZERO, Scaled::from_sp(-hh)),
                        (Scaled::from_sp(hw), Scaled::from_sp(-hh)),
                        (Scaled::from_sp(hw), Scaled::from_sp(hh)),
                        (Scaled::ZERO, Scaled::from_sp(hh)),
                    ],
                    "tl" | "lt" => vec![
                        (Scaled::from_sp(-hw), Scaled::ZERO),
                        (Scaled::from_sp(-hw), Scaled::from_sp(-hh)),
                        (Scaled::ZERO, Scaled::from_sp(-hh)),
                    ],
                    "tr" | "rt" => vec![
                        (Scaled::ZERO, Scaled::from_sp(-hh)),
                        (Scaled::from_sp(hw), Scaled::from_sp(-hh)),
                        (Scaled::from_sp(hw), Scaled::ZERO),
                    ],
                    "bl" | "lb" => vec![
                        (Scaled::from_sp(-hw), Scaled::ZERO),
                        (Scaled::from_sp(-hw), Scaled::from_sp(hh)),
                        (Scaled::ZERO, Scaled::from_sp(hh)),
                    ],
                    _ => vec![
                        (Scaled::ZERO, Scaled::from_sp(hh)),
                        (Scaled::from_sp(hw), Scaled::from_sp(hh)),
                        (Scaled::from_sp(hw), Scaled::ZERO),
                    ],
                };
                let op = VectorOp::Path {
                    points: pts,
                    closed: false,
                    stroke_rgba: Some(color),
                    fill_rgba: None,
                    line_width: lw,
                    dash: DashStyle::Solid,
                    arrow: ArrowKind::None,
                };
                return Some(self.emit_picture_zero_box_op(op, "oval_part", span));
            }
            "circle" => {
                let star = self.consume_optional_star();
                let u = self.current_unitlength();
                let d_raw = self.read_macro_arg();
                let d_exp = self.expand_token_vec(d_raw);
                let d_sp = self
                    .parse_picture_coord(&self.tokens_to_serialized_tex(&d_exp), u)
                    .abs();
                let r = Scaled::from_sp(d_sp / 2);
                let lw = self.current_picture_line_width();
                let color = self.eqtb.color_rgba();
                let op = VectorOp::Ellipse {
                    cx: Scaled::ZERO,
                    cy: Scaled::ZERO,
                    rx: r,
                    ry: r,
                    stroke_rgba: Some(color),
                    fill_rgba: if star { Some(color) } else { None },
                    line_width: lw,
                    dash: DashStyle::Solid,
                };
                return Some(self.emit_picture_zero_box_op(op, "circle", span));
            }
            "line" | "vector" => {
                let u = self.current_unitlength();
                let slope_s = self.try_read_paren_text().unwrap_or_default();
                let (sx, sy) = slope_s
                    .split_once(',')
                    .map(|(a, b)| {
                        (
                            a.trim().parse::<f64>().unwrap_or(1.0),
                            b.trim().parse::<f64>().unwrap_or(0.0),
                        )
                    })
                    .unwrap_or((1.0, 0.0));
                let len_raw = self.read_macro_arg();
                let len_exp = self.expand_token_vec(len_raw);
                let len_sp = self
                    .parse_picture_coord(&self.tokens_to_serialized_tex(&len_exp), u)
                    .abs();
                let (dx_sp, dy_sp) = if sx.abs() < 1e-9 {
                    (0, if sy >= 0.0 { len_sp } else { -len_sp })
                } else {
                    let dx = if sx >= 0.0 { len_sp } else { -len_sp };
                    let dy = (((len_sp as f64) * (sy / sx.abs())).round()).clamp(-1.0e9, 1.0e9) as i32;
                    (dx, dy)
                };
                let lw = self.current_picture_line_width();
                let color = self.eqtb.color_rgba();
                let op = VectorOp::Path {
                    points: vec![
                        (Scaled::ZERO, Scaled::ZERO),
                        (Scaled::from_sp(dx_sp), Scaled::from_sp(-dy_sp)),
                    ],
                    closed: false,
                    stroke_rgba: Some(color),
                    fill_rgba: None,
                    line_width: lw,
                    dash: DashStyle::Solid,
                    arrow: if name == "vector" {
                        ArrowKind::End
                    } else {
                        ArrowKind::None
                    },
                };
                return Some(self.emit_picture_zero_box_op(op, &name, span));
            }
            "qbezier" => {
                let _ = self.try_read_bracket_tokens();
                let u = self.current_unitlength();
                let (x1, y1) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                let (x2, y2) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                let (x3, y3) = self
                    .try_read_paren_text()
                    .map(|s| self.parse_picture_pair(&s, u))
                    .unwrap_or((0, 0));
                let p1 = (x1 as i64, (-y1) as i64);
                let p2 = (x2 as i64, (-y2) as i64);
                let p3 = (x3 as i64, (-y3) as i64);
                let c1 = (
                    Scaled::from_sp(((p1.0 + 2 * p2.0) / 3) as i32),
                    Scaled::from_sp(((p1.1 + 2 * p2.1) / 3) as i32),
                );
                let c2 = (
                    Scaled::from_sp(((p3.0 + 2 * p2.0) / 3) as i32),
                    Scaled::from_sp(((p3.1 + 2 * p2.1) / 3) as i32),
                );
                let lw = self.current_picture_line_width();
                let color = self.eqtb.color_rgba();
                let op = VectorOp::CubicBezier {
                    start: (Scaled::from_sp(p1.0 as i32), Scaled::from_sp(p1.1 as i32)),
                    c1,
                    c2,
                    end: (Scaled::from_sp(p3.0 as i32), Scaled::from_sp(p3.1 as i32)),
                    stroke_rgba: Some(color),
                    line_width: lw,
                    dash: DashStyle::Solid,
                    arrow: ArrowKind::None,
                };
                return Some(self.emit_picture_zero_box_op(op, "qbezier", span));
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn parse_includepdf_pages(opt_s: &str, total_pages: u32) -> Vec<u32> {
        let total = total_pages.max(1);
        let mut items: Vec<&str> = Vec::new();
        let mut d = 0i32;
        let mut start = 0usize;
        for (idx, ch) in opt_s.char_indices() {
            match ch {
                '{' => d += 1,
                '}' => d = (d - 1).max(0),
                ',' if d == 0 => {
                    items.push(&opt_s[start..idx]);
                    start = idx + 1;
                }
                _ => {}
            }
        }
        items.push(&opt_s[start..]);

        let mut pages_spec: Option<&str> = None;
        for kv in items {
            if let Some((k, v)) = kv.split_once('=') {
                if matches!(k.trim(), "pages" | "page") {
                    pages_spec = Some(v.trim());
                }
            }
        }
        let Some(raw_spec) = pages_spec else {
            return vec![1];
        };
        let clean = raw_spec
            .trim()
            .trim_start_matches('{')
            .trim_end_matches('}')
            .trim();
        if clean.is_empty() {
            return vec![1];
        }
        let mut pages = Vec::new();
        for part in clean.split(',') {
            let p = part.trim().trim_matches(|c| c == '{' || c == '}').trim();
            if p.is_empty() {
                continue;
            }
            if p == "-" {
                for n in 1..=total.min(500) {
                    pages.push(n);
                }
            } else if let Some((a_raw, b_raw)) = p.split_once('-') {
                let a_s = a_raw.trim();
                let b_s = b_raw.trim();
                let p_start = if a_s.is_empty() {
                    1
                } else if a_s.eq_ignore_ascii_case("last") {
                    total
                } else {
                    a_s.parse::<u32>().unwrap_or(1).max(1)
                };
                let p_end = if b_s.is_empty() || b_s.eq_ignore_ascii_case("last") {
                    total
                } else {
                    b_s.parse::<u32>().unwrap_or(p_start).max(1)
                };
                let lo = p_start.min(total);
                let hi = p_end.min(total);
                if lo <= hi {
                    for n in lo..=hi {
                        if pages.len() >= 500 {
                            break;
                        }
                        pages.push(n);
                    }
                } else {
                    let mut n = lo;
                    while n >= hi && pages.len() < 500 {
                        pages.push(n);
                        if n == 1 {
                            break;
                        }
                        n -= 1;
                    }
                }
            } else if p.eq_ignore_ascii_case("last") {
                pages.push(total);
            } else if let Ok(n) = p.parse::<u32>() {
                pages.push(n.clamp(1, total));
            }
        }
        if pages.is_empty() {
            vec![1]
        } else {
            pages
        }
    }

    pub(in crate::vm) fn handle_tikz_standalone_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "draw" | "filldraw" | "node" | "coordinate" | "clip" | "shade" | "shadedraw" => {
                let mut stmt_toks = Vec::new();
                let mut depth = 0i32;
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::BeginGroup,
                            ..
                        } => depth += 1,
                        TokenKind::Char {
                            cat: CatCode::EndGroup,
                            ..
                        } => depth = (depth - 1).max(0),
                        TokenKind::Char { ch: ';', .. } if depth == 0 => {
                            stmt_toks.push(t);
                            break;
                        }
                        _ => {}
                    }
                    stmt_toks.push(t);
                }
                let body_str = format!("\\{name} {}", self.tokens_to_serialized_tex(&stmt_toks));
                self.in_hmode_hint = true;
                return Some(self.build_tikz_stomach_command(None, &body_str, span));
            }
            "CompileMatrices" | "UseAllTwocells" | "LaTeXdiagrams" => {}
            "pgfdeclarelayer" | "pgfsetlayers" | "xyoption" => {
                let _ = self.read_macro_arg();
            }
            "SelectTips" | "pgfplotscreateplotcyclelist" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "pgfdeclareimage" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "pgfplotstableread" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                self.approximate(span, "\\pgfplotstableread: table data not loaded");
                let mut skipped = Vec::new();
                while let Some(t) = self.next_raw_token() {
                    match t.kind {
                        TokenKind::Char {
                            cat: CatCode::Space,
                            ..
                        } => skipped.push(t),
                        TokenKind::ControlSeq(cid) => {
                            let cname = self.interner.resolve(cid).to_string();
                            self.define_simple_macro(&cname, 0, "", span);
                            break;
                        }
                        _ => {
                            skipped.push(t);
                            self.push_tokens(skipped);
                            break;
                        }
                    }
                }
            }
            "pgfmathparse" => {
                let _ = self.read_macro_arg();
                self.approximate(span, "\\pgfmathparse: expression not evaluated");
                self.define_simple_macro("pgfmathresult", 0, "0", span);
            }
            "pgfmathsetmacro" | "pgfmathtruncatemacro" => {
                let target_opt = self.read_definable_cs_arg();
                let expr_toks = self.read_macro_arg();
                let exp = self.expand_token_vec(expr_toks);
                let val_s = self.tokens_to_plain_text(&exp);
                let out = match val_s.trim().parse::<f64>() {
                    Ok(v) => {
                        if name == "pgfmathtruncatemacro" {
                            (v as i64).to_string()
                        } else {
                            v.to_string()
                        }
                    }
                    Err(_) => {
                        self.approximate(span, format!("\\{name}: expression not evaluated"));
                        String::from("0")
                    }
                };
                if let Some(tid) = target_opt {
                    let cname = self.interner.resolve(tid).to_string();
                    self.define_simple_macro(&cname, 0, &out, span);
                }
            }
            _ => {}
        }
        None
    }

    pub(in crate::vm) fn estimate_pdf_total_pages(&self, resolved_path: &str, initial: u32) -> u32 {
        let Some(bytes) = self.vfs.read_file(resolved_path) else {
            return initial;
        };
        fn scan_text_for_pages(text: &str) -> (u32, u32) {
            let mut page_objs = 0u32;
            let mut max_count = 0u32;
            let mut pos = 0usize;
            while let Some(rel) = text[pos..].find("/Type") {
                let type_pos = pos + rel;
                let after = type_pos + 5;
                let rest = text[after..].trim_start();
                if rest.starts_with("/Pages") {
                    let d_start = text[..type_pos].rfind("<<").unwrap_or(type_pos.saturating_sub(256));
                    let d_end = text[after..]
                        .find(">>")
                        .map_or((after + 256).min(text.len()), |i| after + i);
                    let dict = &text[d_start..d_end];
                    if let Some(c_idx) = dict.find("/Count") {
                        let num_s = dict[c_idx + 6..].trim_start();
                        let digits: String =
                            num_s.chars().take_while(|c| c.is_ascii_digit()).collect();
                        if let Ok(n) = digits.parse::<u32>() {
                            max_count = max_count.max(n);
                        }
                    }
                } else if rest.starts_with("/Page") {
                    let next_ch = rest.as_bytes().get(5).copied().unwrap_or(b' ');
                    if !next_ch.is_ascii_alphabetic() {
                        page_objs += 1;
                    }
                }
                pos = after;
            }
            (page_objs, max_count)
        }

        let raw_text = String::from_utf8_lossy(&bytes);
        let (mut total_page_objs, mut max_pages_count) = scan_text_for_pages(&raw_text);
        // Check PDF `/Linearized` header `/N <pages>` if present in the first 1 KiB
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
        if head.contains("/Linearized") {
            if let Some(n_idx) = head.find("/N") {
                let after_n = &head[n_idx + 2..];
                if after_n.starts_with(|c: char| c.is_ascii_whitespace()) {
                    let digits: String = after_n
                        .trim_start()
                        .chars()
                        .take_while(|c| c.is_ascii_digit())
                        .collect();
                    if let Ok(n) = digits.parse::<u32>() {
                        max_pages_count = max_pages_count.max(n);
                    }
                }
            }
        }
        if max_pages_count > 1 {
            return max_pages_count;
        }
        if total_page_objs > 1 {
            return total_page_objs;
        }

        // PDF 1.5+ compressed `/ObjStm` streams: inflate small streams via `zlib_decompress_limited`
        let mut cursor = 0usize;
        while cursor + 16 < bytes.len() {
            let Some(s_rel) = bytes[cursor..]
                .windows(6)
                .position(|w| w == b"stream")
            else {
                break;
            };
            let s_pos = cursor + s_rel;
            // Ensure `stream` is not the tail of `endstream`
            if s_pos >= 3 && &bytes[s_pos - 3..s_pos] == b"end" {
                cursor = s_pos + 6;
                continue;
            }
            let hdr_start = s_pos.saturating_sub(256);
            let hdr = String::from_utf8_lossy(&bytes[hdr_start..s_pos]);
            let mut data_start = s_pos + 6;
            if bytes.get(data_start) == Some(&b'\r') {
                data_start += 1;
            }
            if bytes.get(data_start) == Some(&b'\n') {
                data_start += 1;
            }
            let Some(e_rel) = bytes[data_start..]
                .windows(9)
                .position(|w| w == b"endstream")
            else {
                break;
            };
            let data_end = data_start + e_rel;
            cursor = data_end + 9;
            if hdr.contains("/ObjStm") && (data_end - data_start) <= (512 << 10) {
                let mut slice = &bytes[data_start..data_end];
                while slice.last().is_some_and(|&b| b == b'\n' || b == b'\r' || b == b' ') {
                    slice = &slice[..slice.len() - 1];
                }
                if let Ok(inflated) =
                    ferritex_core::zlib::zlib_decompress_limited(slice, 4 << 20)
                {
                    let inf_txt = String::from_utf8_lossy(&inflated);
                    let (po, mc) = scan_text_for_pages(&inf_txt);
                    total_page_objs += po;
                    max_pages_count = max_pages_count.max(mc);
                }
            }
        }
        if max_pages_count > 0 {
            max_pages_count
        } else {
            total_page_objs.max(initial)
        }
    }

    pub(in crate::vm) fn handle_wave4_astro_class_plot_cmd(
        &mut self,
        cs_id: CsId,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let name = self.bound_prim_name(cs_id).to_string();
        match name.as_str() {
            "plotone" => {
                let f = self.read_braced_or_word_text();
                self.in_hmode_hint = true;
                return Some(self.build_includegraphics_cmd("width=0.9\\linewidth", &f, span));
            }
            "plottwo" => {
                let f1 = self.read_braced_or_word_text();
                let f2 = self.read_braced_or_word_text();
                let snip = format!(
                    "\\includegraphics[width=0.47\\linewidth]{{{}}}\\hfill\\includegraphics[width=0.47\\linewidth]{{{}}}",
                    f1.trim(),
                    f2.trim()
                );
                self.push_tex_snippet(&snip, span);
            }
            "plotfiddle" => {
                let f = self.read_braced_or_word_text();
                let vsz = self.read_braced_or_word_text();
                for _ in 0..5 {
                    let _ = self.read_macro_arg();
                }
                self.in_hmode_hint = true;
                return Some(self.build_includegraphics_cmd(
                    &format!("height={}", vsz.trim()),
                    &f,
                    span,
                ));
            }
            "epsscale" => {
                self.approximate(span, "\\epsscale: plot scale ignored");
                let _ = self.read_macro_arg();
            }
            "epsfbox" | "epsffile" => {
                let _ = self.try_read_bracket_tokens();
                let f = self.read_braced_or_word_text();
                let xsz = self.eqtb.dimen(DimenReg::EPSF_XSIZE);
                let ysz = self.eqtb.dimen(DimenReg::EPSF_YSIZE);
                let mut opts = Vec::new();
                if xsz.sp() > 0 {
                    opts.push(format!("width={}sp", xsz.sp()));
                    self.eqtb.set_dimen(DimenReg::EPSF_XSIZE, Scaled::ZERO, false);
                }
                if ysz.sp() > 0 {
                    opts.push(format!("height={}sp", ysz.sp()));
                    self.eqtb.set_dimen(DimenReg::EPSF_YSIZE, Scaled::ZERO, false);
                }
                self.in_hmode_hint = true;
                return Some(self.build_includegraphics_cmd(&opts.join(","), &f, span));
            }
            "apss" => self.push_tokens(Self::str_to_other_tokens("Astrophys. Space Sci.", span)),
            "say" => {
                let body = self.read_macro_arg();
                let mut out = Self::str_to_other_tokens("\u{201C}", span);
                out.extend(body);
                out.extend(Self::str_to_other_tokens("\u{201D}", span));
                self.push_tokens(out);
            }
            "tbl" => {
                let cap = self.read_macro_arg();
                let opt_tab = if self.peek_is_begin_group() {
                    Some(self.read_macro_arg())
                } else {
                    None
                };
                let mut out = self.tokenize_tex_snippet("\\caption{", span);
                out.extend(cap);
                out.push(Token::new(
                    TokenKind::Char {
                        ch: '}',
                        cat: CatCode::EndGroup,
                    },
                    span,
                ));
                if let Some(tab) = opt_tab {
                    out.extend(tab);
                }
                self.push_tokens(out);
            }
            "JournalTitle" => {
                let body = self.read_macro_arg();
                self.push_tokens(body);
            }
            "Title" | "AtlasTitle" => {
                let _ = self.try_read_bracket_tokens();
                self.title_text = self.read_braced_or_word_text();
            }
            "maketitleabstract" => {
                return Some(self.make_title_command(span));
            }
            "authorcr" => {
                self.push_tex_snippet("\\\\", span);
            }
            "coltauthor" | "editors" => {
                let txt = self.read_braced_or_word_text();
                if !txt.trim().is_empty() {
                    self.author_text = txt;
                }
            }
            "oneauthor" => {
                let a = self.read_braced_or_word_text();
                let b = self.read_braced_or_word_text();
                self.author_text = format!("{}\n\u{1E}{}", a.trim(), b.trim());
            }
            "jmlrproceedings" => {
                let _ = self.read_macro_arg();
                let _ = self.read_macro_arg();
            }
            "IEEEyesnumber" | "IEEEnonumber" | "Online" => {}
            "AtlasAbstract" => {
                let body = self.read_macro_arg();
                let mut out = self.tokenize_tex_snippet("\\begin{abstract}", span);
                out.extend(body);
                out.extend(self.tokenize_tex_snippet("\\end{abstract}", span));
                self.push_tokens(out);
            }
            "software" | "facilities" | "facility" | "zap" | "offprints" | "history"
            | "lineheight" | "extraAuth" | "IEEEaftertitletext" | "pretitle" | "posttitle"
            | "preauthor" | "postauthor" | "predate" | "postdate" | "reftitle" | "keyword"
            | "abbreviations" | "authorcontributions" | "conflictsofinterest"
            | "PreprintIdNumber" | "AtlasRefCode" | "AtlasJournal" | "EventShortTitle"
            | "EventLongTitle" | "EventDate" | "EventLocation" | "EventYear" | "EventLogo"
            | "EventAcronym" | "supplement" => {
                let _ = self.try_read_bracket_tokens();
                let _ = self.read_macro_arg();
                // Pure metadata for most classes; these print text or change the title block.
                let approx = match name.as_str() {
                    "software" | "facilities" | "facility" | "keyword" | "abbreviations"
                    | "authorcontributions" | "conflictsofinterest" | "supplement"
                    | "IEEEaftertitletext" | "reftitle" => "text dropped",
                    "pretitle" | "posttitle" | "preauthor" | "postauthor" | "predate"
                    | "postdate" => "title format hook ignored",
                    _ => "",
                };
                if !approx.is_empty() {
                    self.approximate(span, format!("\\{name}: {approx}"));
                }
            }
            _ => {}
        }
        None
    }

    fn split_graphicx_kv_items(opt_s: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut depth = 0i32;
        let mut start = 0usize;
        for (idx, ch) in opt_s.char_indices() {
            match ch {
                '{' => depth += 1,
                '}' => depth = (depth - 1).max(0),
                ',' if depth == 0 => {
                    out.push(&opt_s[start..idx]);
                    start = idx + 1;
                }
                _ => {}
            }
        }
        out.push(&opt_s[start..]);
        out
    }

    fn strip_outer_braces(mut s: &str) -> &str {
        loop {
            s = s.trim();
            if !(s.starts_with('{') && s.ends_with('}') && s.len() >= 2) {
                return s;
            }
            let inner = &s[1..s.len() - 1];
            let mut depth = 0i32;
            let mut balanced = true;
            for ch in inner.chars() {
                match ch {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth < 0 {
                            balanced = false;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if balanced && depth == 0 {
                s = inner;
            } else {
                return s;
            }
        }
    }

    /// Parse a single `\Gin@defaultbp` dimension: bare numbers default to PostScript/PDF `bp`,
    /// while explicit TeX units (`cm`, `mm`, `pt`, `in`, `bp`, `\textwidth`, ...) use `parse_dimen_from_str`.
    fn parse_gin_bp_dimen(&self, raw: &str) -> Scaled {
        let s = Self::strip_outer_braces(raw);
        if s.is_empty() {
            return Scaled::ZERO;
        }
        if s.parse::<f64>().is_ok() {
            self.parse_dimen_from_str(&format!("{s}bp"))
        } else {
            self.parse_dimen_from_str(s)
        }
    }

    /// Parse 4 whitespace-separated `\Gin@defaultbp` dimensions (`trim`, `viewport`, `bb`).
    fn parse_gin_4_dimens(&self, raw: &str) -> Option<[Scaled; 4]> {
        let s = Self::strip_outer_braces(raw);
        let mut raw_toks: Vec<&str> = Vec::new();
        let mut depth = 0i32;
        let mut tok_start: Option<usize> = None;
        for (idx, ch) in s.char_indices() {
            match ch {
                '{' => {
                    if tok_start.is_none() {
                        tok_start = Some(idx);
                    }
                    depth += 1;
                }
                '}' => {
                    depth = (depth - 1).max(0);
                    if tok_start.is_none() {
                        tok_start = Some(idx);
                    }
                }
                c if c.is_ascii_whitespace() && depth == 0 => {
                    if let Some(st) = tok_start.take() {
                        raw_toks.push(&s[st..idx]);
                    }
                }
                _ => {
                    if tok_start.is_none() {
                        tok_start = Some(idx);
                    }
                }
            }
        }
        if let Some(st) = tok_start {
            raw_toks.push(&s[st..]);
        }

        // Merge accidental `<number> <unit>` splits (e.g. `1.6 cm`) if > 4 tokens.
        let mut merged: Vec<String> = Vec::with_capacity(raw_toks.len());
        let mut i = 0usize;
        while i < raw_toks.len() {
            let cur = Self::strip_outer_braces(raw_toks[i]);
            if i + 1 < raw_toks.len() && cur.parse::<f64>().is_ok() {
                let nxt = Self::strip_outer_braces(raw_toks[i + 1]);
                if matches!(
                    nxt.to_ascii_lowercase().as_str(),
                    "pt" | "bp" | "in" | "cm" | "mm" | "pc" | "dd" | "cc" | "sp" | "em" | "ex" | "px"
                ) {
                    merged.push(format!("{cur}{nxt}"));
                    i += 2;
                    continue;
                }
            }
            merged.push(cur.to_string());
            i += 1;
        }

        if merged.len() < 4 {
            return None;
        }
        Some([
            self.parse_gin_bp_dimen(&merged[0]),
            self.parse_gin_bp_dimen(&merged[1]),
            self.parse_gin_bp_dimen(&merged[2]),
            self.parse_gin_bp_dimen(&merged[3]),
        ])
    }

    pub(in crate::vm) fn build_includegraphics_cmd(
        &mut self,
        opt_s: &str,
        raw_file: &str,
        span: SourceSpan,
    ) -> StomachCommand {
        #[derive(Clone, Copy)]
        enum ViewportMode {
            Viewport([Scaled; 4]),
            Trim([Scaled; 4]),
        }

        let mut req_w: Option<Scaled> = None;
        let mut req_h: Option<Scaled> = None;
        let mut scale = 1.0f64;
        let mut angle_deg = 0.0f64;
        let mut page_num = 1u32;
        let mut keep_aspect = false;
        let mut clip = false;
        let mut bb_llx: Option<Scaled> = None;
        let mut bb_lly: Option<Scaled> = None;
        let mut bb_urx: Option<Scaled> = None;
        let mut bb_ury: Option<Scaled> = None;
        let mut nat_w_override: Option<Scaled> = None;
        let mut nat_h_override: Option<Scaled> = None;
        let mut vp_mode: Option<ViewportMode> = None;

        for item in Self::split_graphicx_kv_items(opt_s) {
            let trimmed = item.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed == "keepaspectratio" {
                keep_aspect = true;
                continue;
            }
            if trimmed == "clip" {
                clip = true;
                continue;
            }
            if let Some((k_raw, v_raw)) = trimmed.split_once('=') {
                let k = k_raw.trim();
                let v = Self::strip_outer_braces(v_raw);
                match k {
                    "width" => req_w = Some(self.parse_dimen_from_str(v)),
                    "height" | "totalheight" => req_h = Some(self.parse_dimen_from_str(v)),
                    "scale" => scale = v.parse::<f64>().unwrap_or(1.0),
                    "angle" => angle_deg = v.parse::<f64>().unwrap_or(0.0),
                    "page" => page_num = v.parse::<u32>().unwrap_or(1).max(1),
                    "keepaspectratio" => keep_aspect = !v.eq_ignore_ascii_case("false"),
                    "clip" => clip = !v.eq_ignore_ascii_case("false"),
                    "bb" => {
                        if let Some(b) = self.parse_gin_4_dimens(v) {
                            bb_llx = Some(b[0]);
                            bb_lly = Some(b[1]);
                            bb_urx = Some(b[2]);
                            bb_ury = Some(b[3]);
                        }
                    }
                    "bbllx" => bb_llx = Some(self.parse_gin_bp_dimen(v)),
                    "bblly" => bb_lly = Some(self.parse_gin_bp_dimen(v)),
                    "bburx" => bb_urx = Some(self.parse_gin_bp_dimen(v)),
                    "bbury" => bb_ury = Some(self.parse_gin_bp_dimen(v)),
                    "natwidth" => nat_w_override = Some(self.parse_gin_bp_dimen(v)),
                    "natheight" => nat_h_override = Some(self.parse_gin_bp_dimen(v)),
                    "viewport" => {
                        if let Some(vp) = self.parse_gin_4_dimens(v) {
                            vp_mode = Some(ViewportMode::Viewport(vp));
                        }
                    }
                    "trim" => {
                        if let Some(tr) = self.parse_gin_4_dimens(v) {
                            vp_mode = Some(ViewportMode::Trim(tr));
                        }
                    }
                    _ => {}
                }
            }
        }

        let (resolved_path, mut nat_w, mut nat_h, _, is_eps) =
            self.resolve_and_measure_graphic_ext(raw_file, span);
        if page_num > 1 && !is_eps {
            if let Some(bytes) = self.vfs.read_file(&resolved_path) {
                if let Some(meta) = inspect_graphic_page_bytes(&bytes, page_num) {
                    nat_w = meta.natural_width;
                    nat_h = meta.natural_height;
                }
            }
        }

        let has_bb = bb_llx.is_some()
            || bb_lly.is_some()
            || bb_urx.is_some()
            || bb_ury.is_some()
            || nat_w_override.is_some()
            || nat_h_override.is_some();
        let base_llx = bb_llx.unwrap_or(Scaled::ZERO);
        let base_lly = bb_lly.unwrap_or(Scaled::ZERO);
        let base_urx = bb_urx.or(nat_w_override).unwrap_or(nat_w);
        let base_ury = bb_ury.or(nat_h_override).unwrap_or(nat_h);

        let (llx, lly, urx, ury) = match vp_mode {
            Some(ViewportMode::Viewport([vx0, vy0, vx1, vy1])) => {
                (base_llx + vx0, base_lly + vy0, base_llx + vx1, base_lly + vy1)
            }
            Some(ViewportMode::Trim([l, b, r, t])) => {
                (base_llx + l, base_lly + b, base_urx - r, base_ury - t)
            }
            None => (base_llx, base_lly, base_urx, base_ury),
        };

        let crop_w = (urx - llx).max(Scaled::ONE_PT);
        let crop_h = (ury - lly).max(Scaled::ONE_PT);
        let crop = if has_bb || vp_mode.is_some() || clip {
            Some(ImageCrop {
                llx,
                lly,
                urx: llx + crop_w,
                ury: lly + crop_h,
                nat_w: nat_w.max(Scaled::ONE_PT),
                nat_h: nat_h.max(Scaled::ONE_PT),
                clip,
            })
        } else {
            None
        };

        let rot_quarter = {
            let m = angle_deg.rem_euclid(360.0);
            (60.0..=120.0).contains(&m) || (240.0..=300.0).contains(&m)
        };
        let (eff_nat_w, eff_nat_h) = if is_eps && rot_quarter {
            (crop_h, crop_w)
        } else {
            (crop_w, crop_h)
        };
        let (width, height) = Self::compute_scaled_dimensions(
            eff_nat_w,
            eff_nat_h,
            req_w,
            req_h,
            scale,
            keep_aspect,
        );
        let angle_milli_deg = (angle_deg * 1000.0).round() as i32;
        let memo_key = det_hash128(&(
            "includegraphics",
            &resolved_path,
            width.sp(),
            height.sp(),
            page_num,
            angle_milli_deg,
            crop,
        ));

        if is_eps {
            return StomachCommand::TikzDiagram {
                diagram: CompiledTikzDiagram {
                    width,
                    height,
                    ops: Vec::new(),
                    labels: Vec::new(),
                },
                evaluated_labels: Vec::new(),
                memo_key,
                span,
            };
        }

        StomachCommand::IncludeImage {
            asset_path: resolved_path,
            width,
            height,
            page_num,
            angle_milli_deg,
            crop,
            memo_key,
            span,
        }
    }

    pub(in crate::vm) fn resolve_and_measure_graphic(
        &mut self,
        raw_file: &str,
        span: SourceSpan,
    ) -> (String, Scaled, Scaled, u32) {
        let (path, w, h, pages, is_eps) = self.resolve_and_measure_graphic_ext(raw_file, span);
        let tagged = if is_eps {
            format!("__eps__:{path}")
        } else {
            path
        };
        (tagged, w, h, pages)
    }

    pub(in crate::vm) fn resolve_and_measure_graphic_ext(
        &mut self,
        raw_file: &str,
        span: SourceSpan,
    ) -> (String, Scaled, Scaled, u32, bool) {
        if let Some((path, w, h, pages)) = self.try_resolve_graphic(raw_file) {
            return (path, w, h, pages, false);
        }
        if let Some((eps_path, w, h)) = self.try_resolve_eps_graphic(raw_file) {
            self.report(
                Severity::Warning,
                span,
                format!(
                    "EPS graphic `{eps_path}' has no PDF/PNG conversion; using BoundingBox dimensions"
                ),
            );
            return (eps_path, w, h, 1, true);
        }
        let clean = raw_file.trim().trim_matches('"');
        self.report(
            Severity::Error,
            span,
            format!("File `{clean}' not found (or not a supported PDF, PNG or JPEG image)"),
        );
        (
            clean.to_string(),
            Scaled::from_pt_int(160),
            Scaled::from_pt_int(100),
            1,
            false,
        )
    }

    pub(in crate::vm) fn graphic_search_prefixes(&self) -> Vec<String> {
        let mut prefixes = Vec::with_capacity(self.graphics_paths.len() + 4);
        prefixes.push(String::new());
        for gp in &self.graphics_paths {
            if !prefixes.contains(gp) {
                prefixes.push(gp.clone());
            }
            let stripped = gp.trim_start_matches("./").to_string();
            if !stripped.is_empty() && !prefixes.contains(&stripped) {
                prefixes.push(stripped);
            }
        }
        for frame in self.input_stack.iter().rev() {
            if let InputFrame::Source { file_id, .. } = frame {
                if let Some(fname) = self.input_files.get(file_id.0 as usize) {
                    if let Some((dir, _)) = fname.rsplit_once('/') {
                        let d = dir.trim_start_matches("./");
                        if !d.is_empty() && d != "." {
                            let pref = format!("{d}/");
                            if !prefixes.contains(&pref) {
                                prefixes.push(pref);
                            }
                        }
                    }
                }
            }
        }
        prefixes
    }

    pub(in crate::vm) fn graphic_case_stems(path: &str) -> Vec<String> {
        let mut out = vec![path.to_string()];
        if let Some(stripped) = path.strip_prefix("./") {
            if !stripped.is_empty() && !out.contains(&stripped.to_string()) {
                out.push(stripped.to_string());
            }
        }
        let (dir_prefix, base) = match path.trim_start_matches("./").rsplit_once('/') {
            Some((d, b)) => (format!("{d}/"), b),
            None => (String::new(), path.trim_start_matches("./")),
        };
        if !base.is_empty() {
            let mut chars = base.chars();
            if let Some(first) = chars.next() {
                let rest = chars.as_str();
                for alt_first in [first.to_ascii_uppercase(), first.to_ascii_lowercase()] {
                    let cand = format!("{dir_prefix}{alt_first}{rest}");
                    if !out.contains(&cand) {
                        out.push(cand);
                    }
                }
            }
            let up = format!("{dir_prefix}{}", base.to_ascii_uppercase());
            if !out.contains(&up) {
                out.push(up);
            }
            let lo = format!("{dir_prefix}{}", base.to_ascii_lowercase());
            if !out.contains(&lo) {
                out.push(lo);
            }
        }
        out
    }

    pub(in crate::vm) fn try_resolve_graphic(&self, raw_file: &str) -> Option<(String, Scaled, Scaled, u32)> {
        let unquoted = raw_file.trim().replace('"', "");
        let clean = unquoted.trim();
        if clean.is_empty() {
            return None;
        }
        let base_part = clean.rsplit('/').next().unwrap_or(clean);
        let has_ext = base_part.contains('.');
        let lower_base = base_part.to_ascii_lowercase();
        let is_ps_ext = lower_base.ends_with(".eps")
            || lower_base.ends_with(".ps")
            || lower_base.ends_with(".epsi")
            || lower_base.ends_with(".epsf");

        let prefixes = self.graphic_search_prefixes();
        let stems = Self::graphic_case_stems(clean);

        for pref in &prefixes {
            if !has_ext {
                for s in &stems {
                    for ext in [
                        ".pdf", ".PDF", ".png", ".PNG", ".jpg", ".JPG", ".jpeg", ".JPEG", "",
                    ] {
                        let cand = format!("{pref}{s}{ext}");
                        if let Some(bytes) = self.vfs.read_file(&cand) {
                            if let Some(meta) = inspect_graphic_bytes(&bytes) {
                                return Some((
                                    cand,
                                    meta.natural_width,
                                    meta.natural_height,
                                    meta.page_count,
                                ));
                            }
                        }
                    }
                }
            } else if !is_ps_ext {
                for s in &stems {
                    let dot = s.rfind('.').unwrap_or(s.len());
                    let stem_part = &s[..dot];
                    let ext_part = &s[dot..];
                    for alt_ext in [
                        ext_part.to_string(),
                        ext_part.to_ascii_lowercase(),
                        ext_part.to_ascii_uppercase(),
                    ] {
                        let cand = format!("{pref}{stem_part}{alt_ext}");
                        if let Some(bytes) = self.vfs.read_file(&cand) {
                            if let Some(meta) = inspect_graphic_bytes(&bytes) {
                                return Some((
                                    cand,
                                    meta.natural_width,
                                    meta.natural_height,
                                    meta.page_count,
                                ));
                            }
                        }
                    }
                }
            } else {
                // `epstopdf` fallback: when `foo.eps` or `foo.ps` is requested, check pre-converted PDFs/PNGs/JPGs first.
                for s in &stems {
                    let dot = s.rfind('.').unwrap_or(s.len());
                    let stem = &s[..dot];
                    for alt in [
                        format!("{pref}{stem}-eps-converted-to.pdf"),
                        format!("{pref}{stem}-eps-converted-to.PDF"),
                        format!("{pref}{stem}.pdf"),
                        format!("{pref}{stem}.PDF"),
                        format!("{pref}{stem}.png"),
                        format!("{pref}{stem}.PNG"),
                        format!("{pref}{stem}.jpg"),
                        format!("{pref}{stem}.JPG"),
                    ] {
                        if let Some(bytes) = self.vfs.read_file(&alt) {
                            if let Some(meta) = inspect_graphic_bytes(&bytes) {
                                return Some((
                                    alt,
                                    meta.natural_width,
                                    meta.natural_height,
                                    meta.page_count,
                                ));
                            }
                        }
                    }
                }
            }
        }
        None
    }

    pub(in crate::vm) fn try_resolve_eps_graphic(&self, raw_file: &str) -> Option<(String, Scaled, Scaled)> {
        let unquoted = raw_file.trim().replace('"', "");
        let clean = unquoted.trim();
        if clean.is_empty() {
            return None;
        }
        let base_part = clean.rsplit('/').next().unwrap_or(clean);
        let has_ext = base_part.contains('.');
        let lower_base = base_part.to_ascii_lowercase();
        let is_ps_ext = lower_base.ends_with(".eps")
            || lower_base.ends_with(".ps")
            || lower_base.ends_with(".epsi")
            || lower_base.ends_with(".epsf");
        if has_ext && !is_ps_ext {
            return None;
        }

        let prefixes = self.graphic_search_prefixes();
        let stems = Self::graphic_case_stems(clean);
        for pref in &prefixes {
            for s in &stems {
                if has_ext {
                    let dot = s.rfind('.').unwrap_or(s.len());
                    let stem_part = &s[..dot];
                    let ext_part = &s[dot..];
                    for alt_ext in [
                        ext_part.to_string(),
                        ext_part.to_ascii_lowercase(),
                        ext_part.to_ascii_uppercase(),
                    ] {
                        let cand = format!("{pref}{stem_part}{alt_ext}");
                        if let Some(bytes) = self.vfs.read_file(&cand) {
                            let (w, h) = Self::parse_eps_bounding_box(&bytes);
                            return Some((cand, w, h));
                        }
                    }
                } else {
                    for ext in [".eps", ".EPS", ".ps", ".PS", ".epsi", ".epsf"] {
                        let cand = format!("{pref}{s}{ext}");
                        if let Some(bytes) = self.vfs.read_file(&cand) {
                            let (w, h) = Self::parse_eps_bounding_box(&bytes);
                            return Some((cand, w, h));
                        }
                    }
                }
            }
        }
        None
    }

    pub(in crate::vm) fn parse_eps_bounding_box(bytes: &[u8]) -> (Scaled, Scaled) {
        fn scan_chunk(chunk: &[u8]) -> Option<(f64, f64)> {
            let text = String::from_utf8_lossy(chunk);
            let mut fallback_bb: Option<(f64, f64)> = None;
            for line in text.lines() {
                let trimmed = line.trim_start();
                let (is_hires, rest) = if let Some(r) = trimmed.strip_prefix("%%HiResBoundingBox:") {
                    (true, r.trim())
                } else if let Some(r) = trimmed.strip_prefix("%%BoundingBox:") {
                    (false, r.trim())
                } else {
                    continue;
                };
                if rest.starts_with("(atend)") {
                    continue;
                }
                let mut nums = rest
                    .split_whitespace()
                    .filter_map(|tok| tok.parse::<f64>().ok());
                if let (Some(llx), Some(lly), Some(urx), Some(ury)) =
                    (nums.next(), nums.next(), nums.next(), nums.next())
                {
                    let w_bp = (urx - llx).abs();
                    let h_bp = (ury - lly).abs();
                    if w_bp > 0.1 && h_bp > 0.1 && w_bp.is_finite() && h_bp.is_finite() {
                        if is_hires {
                            return Some((w_bp, h_bp));
                        }
                        if fallback_bb.is_none() {
                            fallback_bb = Some((w_bp, h_bp));
                        }
                    }
                }
            }
            fallback_bb
        }

        let head_len = bytes.len().min(32768);
        let found = scan_chunk(&bytes[..head_len]).or_else(|| {
            if bytes.len() > 8192 {
                scan_chunk(&bytes[bytes.len() - 8192..])
            } else {
                None
            }
        });
        if let Some((w_bp, h_bp)) = found {
            // 1 PostScript big point (bp) = 72.27 / 72.0 TeX pt.
            let w_pt = (w_bp * 72.27 / 72.0).clamp(1.0, 2000.0);
            let h_pt = (h_bp * 72.27 / 72.0).clamp(1.0, 2000.0);
            (Scaled::from_pt_f64(w_pt), Scaled::from_pt_f64(h_pt))
        } else {
            (Scaled::from_pt_int(180), Scaled::from_pt_int(120))
        }
    }

    pub(in crate::vm) fn compute_scaled_dimensions(
        nat_w: Scaled,
        nat_h: Scaled,
        req_w: Option<Scaled>,
        req_h: Option<Scaled>,
        scale: f64,
        keep_aspect: bool,
    ) -> (Scaled, Scaled) {
        let nw = nat_w.to_pt_f64().max(1.0);
        let nh = nat_h.to_pt_f64().max(1.0);
        let (mut w_pt, mut h_pt) = match (req_w, req_h) {
            (Some(w), Some(h)) => {
                let rw = w.to_pt_f64().max(1.0);
                let rh = h.to_pt_f64().max(1.0);
                if keep_aspect {
                    let s = (rw / nw).min(rh / nh);
                    (nw * s, nh * s)
                } else {
                    (rw, rh)
                }
            }
            (Some(w), None) => {
                let rw = w.to_pt_f64().max(1.0);
                (rw, nh * (rw / nw))
            }
            (None, Some(h)) => {
                let rh = h.to_pt_f64().max(1.0);
                (nw * (rh / nh), rh)
            }
            (None, None) => (nw, nh),
        };
        if (scale - 1.0).abs() > 1e-6 {
            w_pt *= scale;
            h_pt *= scale;
        }
        (
            Scaled::from_pt_f64(w_pt.max(2.0)),
            Scaled::from_pt_f64(h_pt.max(2.0)),
        )
    }

    pub(in crate::vm) fn read_raw_tikz_env_body(&mut self) -> String {
        let mut body_toks = Vec::new();
        let mut depth = 1i32;
        while let Some(tok) = self.next_raw_token() {
            if let TokenKind::ControlSeq(id) = tok.kind {
                let name = self.interner.resolve(id).to_string();
                if name == "begin" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == "tikzpicture" {
                        depth += 1;
                    }
                    continue;
                } else if name == "end" {
                    let sub = self.read_braced_or_word_text();
                    if sub.trim() == "tikzpicture" {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    continue;
                }
            }
            body_toks.push(tok);
        }
        self.tokens_to_serialized_tex(&body_toks)
    }

    pub(in crate::vm) fn append_preamble_tikz_style(&mut self, kv: &str, span: SourceSpan) {
        let trimmed = kv.trim();
        if trimmed.is_empty() {
            return;
        }
        let id = self.interner.intern("__ftx_tikz_styles");
        let existing = match self.eqtb.cs(id) {
            CsBinding::Macro(mid) => self.tokens_to_serialized_tex(&self.macros.get(mid).body),
            _ => String::new(),
        };
        let combined = if existing.is_empty() {
            trimmed.to_string()
        } else {
            format!("{existing},{trimmed}")
        };
        let global = self.eqtb.group_level() <= 1;
        let body = self.tokenize_tex_snippet(&combined, span);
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
        self.eqtb.set_cs(id, CsBinding::Macro(mid), global);
        self.maybe_collect_macros();
    }

    pub(in crate::vm) fn build_tikz_stomach_command(
        &mut self,
        pic_opts: Option<&str>,
        body_str: &str,
        span: SourceSpan,
    ) -> StomachCommand {
        let global_styles = self
            .interner
            .lookup("__ftx_tikz_styles")
            .and_then(|id| match self.eqtb.cs(id) {
                CsBinding::Macro(mid) => {
                    Some(self.tokens_to_serialized_tex(&self.macros.get(mid).body))
                }
                _ => None,
            })
            .unwrap_or_default();
        let merged_opts = match (global_styles.is_empty(), pic_opts) {
            (true, opt) => opt.map(str::to_string),
            (false, None) => Some(global_styles),
            (false, Some(o)) if o.trim().is_empty() => Some(global_styles),
            (false, Some(o)) => Some(format!("{global_styles},{o}")),
        };
        let effective_opts = merged_opts.as_deref();
        let base_color = self.eqtb.color_rgba();
        let _ = compile_tikzpicture;
        let (diagram, tikz_approx) = crate::tikz::compile_tikzpicture_checked(
            effective_opts,
            body_str,
            &self.color_palette,
            base_color,
        );
        for what in tikz_approx {
            self.approximate(span, what);
        }
        let mut evaluated_labels = Vec::with_capacity(diagram.labels.len());

        for lb in &diagram.labels {
            let cell = self.eval_tex_snippet_to_cell(&lb.raw_tex);
            evaluated_labels.push((lb.clone(), cell));
        }

        let memo_key = det_hash128(&(
            "tikzpicture",
            effective_opts.unwrap_or(""),
            body_str,
            base_color,
            self.eqtb.font().size_sp.sp(),
        ));

        StomachCommand::TikzDiagram {
            diagram,
            evaluated_labels,
            memo_key,
            span,
        }
    }
}
