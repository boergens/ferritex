//! Class and package page geometry (`\documentclass`, `geometry`, `\begin{document}`).

use super::*;

/// Bind class-specific TeX Live virtual fonts at `\begin{document}` (before checkpoint 0 is
/// captured): for `acmart` (`cls_kind == 3`), load `omlnxlmi.fd` (`nxlmi03`/`037`/`035` ->
/// `LibertineMathMI`) into `\fam1` and `LinLibertineT-tlf-ot1` when TeX Live provides them;
/// for conference packages that load Times (`spconf`, `aaai`, `ijcai`, `naacl`, `interspeech`),
/// activate `ptmr7t` virtual fonts.
pub(in crate::engine) fn activate_class_fonts(
    eqtb: &mut Eqtb,
    fonts: &mut FontSystem,
    vfs: &dyn VirtualFileSystem,
) {
    let flags = eqtb.count(LAYOUT_CLASS_REG);
    let cls_kind = flags & 0xFF;
    if (flags & LAYOUT_FLAG_TIMES_FONT) != 0 {
        fonts.activate_times_virtual_fonts(vfs);
    }
    if cls_kind == 3 {
        if eqtb.math_fam_font(0, 1) == 0 && vfs.read_tfm("nxlmi03").is_some() {
            let tiers = [
                (0usize, "nxlmi03", Scaled::from_pt_int(10)),
                (1usize, "nxlmi037", Scaled::from_pt_f64(7.3)),
                (2usize, "nxlmi035", Scaled::from_pt_f64(5.5)),
            ];
            for (tier, tfm_name, sz) in tiers {
                let fk = fonts.shared_font(tfm_name, sz, vfs);
                fonts.set_skewchar(fk.tfm_id, 127);
                eqtb.set_math_fam_font(tier, 1, fk.tfm_id, true);
            }
        }
        if vfs.read_tfm("LinLibertineT-tlf-ot1").is_some() {
            let _ = fonts.shared_font("LinLibertineT-tlf-ot1", Scaled::from_pt_int(10), vfs);
        }
    }
}

pub(in crate::engine) fn parse_tex_dimen_pt(s: &str, pw: Scaled, ph: Scaled) -> Option<Scaled> {
    let t = s.trim().trim_matches(|c| c == '{' || c == '}').trim();
    if t.is_empty() {
        return None;
    }
    for (kw, base) in [
        ("\\paperwidth", pw),
        ("\\textwidth", pw),
        ("\\paperheight", ph),
    ] {
        if let Some(prefix) = t.strip_suffix(kw) {
            let mul = if prefix.trim().is_empty() {
                1.0
            } else {
                prefix.trim().parse::<f64>().ok()?
            };
            return Some(Scaled::from_sp((base.sp() as f64 * mul).round() as i32));
        }
    }
    let units: [(&str, f64); 9] = [
        ("truein", 72.27),
        ("truecm", 72.27 / 2.54),
        ("truemm", 72.27 / 25.4),
        ("truept", 1.0),
        ("pt", 1.0),
        ("in", 72.27),
        ("cm", 72.27 / 2.54),
        ("mm", 72.27 / 25.4),
        ("bp", 72.27 / 72.0),
    ];
    let lower = t.to_ascii_lowercase();
    for (u, factor) in units {
        if let Some(num_s) = lower.strip_suffix(u) {
            let v = num_s.trim().parse::<f64>().ok()?;
            return Some(Scaled::from_pt_f64(v * factor));
        }
    }
    for (u, factor) in [("pc", 12.0), ("dd", 1238.0 / 1157.0), ("cc", 14856.0 / 1157.0)] {
        if let Some(num_s) = lower.strip_suffix(u) {
            let v = num_s.trim().parse::<f64>().ok()?;
            return Some(Scaled::from_pt_f64(v * factor));
        }
    }
    if let Some(num_s) = lower.strip_suffix("sp") {
        let sp = num_s.trim().parse::<i32>().ok()?;
        return Some(Scaled::from_sp(sp));
    }
    None
}

pub(in crate::engine) fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

impl PreambleGeometrySpec {
    pub(in crate::engine) fn parse_opts(&mut self, opts: &str, cur_pw: Scaled, cur_ph: Scaled) {
        self.seen = true;
        self.tw_overridden_after = false;
        self.th_overridden_after = false;
        let (pw, ph) = self.paper_size.unwrap_or((cur_pw, cur_ph));
        for raw_item in split_top_level_commas(opts) {
            let item = raw_item.trim();
            if item.is_empty() {
                continue;
            }
            if let Some((k_raw, v_raw)) = item.split_once('=') {
                let k = k_raw.trim().to_ascii_lowercase();
                let v = v_raw.trim();
                let inner = v.trim_matches(|c| c == '{' || c == '}').trim();
                match k.as_str() {
                    "margin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Some(hm) = parse_tex_dimen_pt(a, pw, ph) {
                                self.left = Some(hm);
                                self.right = Some(hm);
                            }
                            if let Some(vm) = parse_tex_dimen_pt(b, pw, ph) {
                                self.top = Some(vm);
                                self.bottom = Some(vm);
                            }
                        } else if let Some(m) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.left = Some(m);
                            self.right = Some(m);
                            self.top = Some(m);
                            self.bottom = Some(m);
                        }
                    }
                    "hmargin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            self.left = parse_tex_dimen_pt(a, pw, ph);
                            self.right = parse_tex_dimen_pt(b, pw, ph);
                        } else if let Some(m) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.left = Some(m);
                            self.right = Some(m);
                        }
                    }
                    "vmargin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            self.top = parse_tex_dimen_pt(a, pw, ph);
                            self.bottom = parse_tex_dimen_pt(b, pw, ph);
                        } else if let Some(m) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.top = Some(m);
                            self.bottom = Some(m);
                        }
                    }
                    "left" | "lmargin" | "inner" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.left = Some(d);
                        }
                    }
                    "right" | "rmargin" | "outer" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.right = Some(d);
                        }
                    }
                    "top" | "tmargin" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.top = Some(d);
                        }
                    }
                    "bottom" | "bmargin" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.bottom = Some(d);
                        }
                    }
                    "textwidth" | "width" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.width = Some(d);
                        }
                    }
                    "textheight" | "height" => {
                        if let Some(d) = parse_tex_dimen_pt(inner, pw, ph) {
                            self.height = Some(d);
                        }
                    }
                    "total" | "body" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Some(w) = parse_tex_dimen_pt(a, pw, ph) {
                                self.width = Some(w);
                            }
                            if let Some(h) = parse_tex_dimen_pt(b, pw, ph) {
                                self.height = Some(h);
                            }
                        }
                    }
                    "scale" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Ok(sx) = a.trim().parse::<f64>() {
                                self.scale_x = Some(sx.clamp(0.2, 0.98));
                            }
                            if let Ok(sy) = b.trim().parse::<f64>() {
                                self.scale_y = Some(sy.clamp(0.2, 0.98));
                            }
                        } else if let Ok(s) = inner.parse::<f64>() {
                            let sc = s.clamp(0.2, 0.98);
                            self.scale_x = Some(sc);
                            self.scale_y = Some(sc);
                        }
                    }
                    "hscale" => {
                        if let Ok(s) = inner.parse::<f64>() {
                            self.scale_x = Some(s.clamp(0.2, 0.98));
                        }
                    }
                    "vscale" => {
                        if let Ok(s) = inner.parse::<f64>() {
                            self.scale_y = Some(s.clamp(0.2, 0.98));
                        }
                    }
                    _ => {}
                }
            } else {
                match item.to_ascii_lowercase().as_str() {
                    "a4paper" => {
                        self.paper_size = Some((
                            Scaled::from_pt_f64(597.50787),
                            Scaled::from_pt_f64(845.04684),
                        ));
                    }
                    "letterpaper" => {
                        self.paper_size = Some((
                            Scaled::from_pt_f64(614.295),
                            Scaled::from_pt_f64(794.96999),
                        ));
                    }
                    "landscape" => self.landscape = true,
                    "portrait" => self.landscape = false,
                    _ => {}
                }
            }
        }
    }

    pub(in crate::engine) fn apply(&self, eqtb: &mut Eqtb) {
        if !self.seen {
            return;
        }
        if let Some((mut pw, mut ph)) = self.paper_size {
            if self.landscape && pw < ph {
                core::mem::swap(&mut pw, &mut ph);
            }
            eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pw, true);
            eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, ph, true);
        } else if self.landscape {
            let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
            let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
            if pw < ph {
                eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, ph, true);
                eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pw, true);
            }
        }
        let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let cols = eqtb.count(CountReg::COLUMN_COUNT);

        if !self.tw_overridden_after {
            let def_w = Scaled::from_sp((pw.sp() as f64 * self.scale_x.unwrap_or(0.7)).round() as i32);
            let (tw, hoff) = match (self.left, self.right, self.width) {
                (Some(l), Some(r), _) => (pw - l - r, l),
                (Some(l), None, Some(w)) => (w, l),
                (None, Some(r), Some(w)) => (w, pw - r - w),
                (None, None, Some(w)) => (w, Scaled::from_sp((pw.sp() - w.sp()) / 2)),
                (Some(l), None, None) => (def_w, l),
                (None, Some(r), None) => (def_w, pw - r - def_w),
                (None, None, None) => (def_w, Scaled::from_sp((pw.sp() - def_w.sp()) / 2)),
            };
            if tw > Scaled::from_pt_int(72) && tw < pw {
                eqtb.set_dimen(DimenReg::HOFFSET, hoff.max(Scaled::from_pt_int(12)), true);
                eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, tw, true);
                if cols >= 2 {
                    let cs = eqtb.dimen(DimenReg::COLUMN_SEP);
                    let cw = Scaled::from_sp(((tw - cs).sp()).max(1) / 2);
                    eqtb.set_dimen(DimenReg::HSIZE, cw, true);
                    eqtb.set_dimen(DimenReg::COLUMNWIDTH, cw, true);
                } else {
                    eqtb.set_dimen(DimenReg::HSIZE, tw, true);
                    eqtb.set_dimen(DimenReg::COLUMNWIDTH, tw, true);
                }
            }
        }

        if !self.th_overridden_after {
            let def_h = Scaled::from_sp((ph.sp() as f64 * self.scale_y.unwrap_or(0.7)).round() as i32);
            let (th, voff) = match (self.top, self.bottom, self.height) {
                (Some(t), Some(b), _) => (ph - t - b, t),
                (Some(t), None, Some(h)) => (h, t),
                (None, Some(b), Some(h)) => (h, ph - b - h),
                (None, None, Some(h)) => (h, Scaled::from_sp(((ph.sp() - h.sp()) as i64 * 2 / 5) as i32)),
                (Some(t), None, None) => (def_h, t),
                (None, Some(b), None) => (def_h, ph - b - def_h),
                (None, None, None) => (def_h, Scaled::from_sp(((ph.sp() - def_h.sp()) as i64 * 2 / 5) as i32)),
            };
            if th > Scaled::from_pt_int(72) && th < ph {
                eqtb.set_dimen(DimenReg::VOFFSET, voff.max(Scaled::from_pt_int(12)), true);
                eqtb.set_dimen(DimenReg::VSIZE, th, true);
            }
        }
        eqtb.set_count(
            LAYOUT_CLASS_REG,
            eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
            true,
        );
    }
}

pub(in crate::engine) fn set_layout_box_1col(eqtb: &mut Eqtb, tw: Scaled, th: Scaled, voff_opt: Option<Scaled>) {
    let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
    let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
    let eff_tw = tw.min(pw - Scaled::from_pt_int(36));
    let hoff = Scaled::from_sp((pw.sp() - eff_tw.sp()) / 2);
    let voff = voff_opt.unwrap_or_else(|| Scaled::from_sp((ph.sp() - th.sp()).max(36 * 65536) / 2));
    let eff_th = th.min(ph - voff - Scaled::from_pt_int(24));
    eqtb.set_dimen(DimenReg::HOFFSET, hoff, true);
    eqtb.set_dimen(DimenReg::VOFFSET, voff, true);
    eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, eff_tw, true);
    if eqtb.count(CountReg::COLUMN_COUNT) >= 2 {
        let cs = eqtb.dimen(DimenReg::COLUMN_SEP);
        let cw = Scaled::from_sp(((eff_tw - cs).sp()).max(1) / 2);
        eqtb.set_dimen(DimenReg::HSIZE, cw, true);
        eqtb.set_dimen(DimenReg::COLUMNWIDTH, cw, true);
    } else {
        eqtb.set_dimen(DimenReg::HSIZE, eff_tw, true);
        eqtb.set_dimen(DimenReg::COLUMNWIDTH, eff_tw, true);
    }
    eqtb.set_dimen(DimenReg::VSIZE, eff_th, true);
}

pub(in crate::engine) fn set_layout_box_2col(
    eqtb: &mut Eqtb,
    tw: Scaled,
    th: Scaled,
    cs: Scaled,
    voff_opt: Option<Scaled>,
) {
    let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
    let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
    let eff_tw = tw.min(pw - Scaled::from_pt_int(36));
    let cw = Scaled::from_sp((eff_tw.sp() - cs.sp()) / 2);
    let hoff = Scaled::from_sp((pw.sp() - eff_tw.sp()) / 2);
    let voff = voff_opt.unwrap_or_else(|| Scaled::from_sp((ph.sp() - th.sp()).max(36 * 65536) / 2));
    let eff_th = th.min(ph - voff - Scaled::from_pt_int(24));
    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
    eqtb.set_count(CountReg::FLUSH_BOTTOM, 1, true);
    eqtb.set_dimen(DimenReg::HOFFSET, hoff, true);
    eqtb.set_dimen(DimenReg::VOFFSET, voff, true);
    eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, eff_tw, true);
    eqtb.set_dimen(DimenReg::COLUMN_SEP, cs, true);
    eqtb.set_dimen(DimenReg::HSIZE, cw, true);
    eqtb.set_dimen(DimenReg::COLUMNWIDTH, cw, true);
    eqtb.set_dimen(DimenReg::VSIZE, eff_th, true);
}

/// Inspect uncommented preamble commands up to `\begin{document}` (before checkpoint 0 is
/// captured) to configure class layout IDs (`amsart`, `llncs`, `elsarticle`, `aa`, `mnras`,
/// `svjour3`, `iopart`, `aastex63`) and common preprint/conference layout packages (`spconf`,
/// `aaai*`, `ijcai*`, `naacl*`, `interspeech*`, `arxiv`, `jheppub`, `jcappub`, `jmlr2e`,
/// `fullpage`, `a4wide`, `setspace`, and full `geometry.sty` margin/body options).
pub(in crate::engine) fn configure_preamble_layout(source: &[u8], eqtb: &mut Eqtb) {
    let cap = source.len().min(256 * 1024);
    let mut clean = String::with_capacity(cap.min(8192));
    let mut i = 0usize;
    while i < cap {
        if source[i] == b'%' {
            while i < cap && source[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if source[i] == b'\\' && source[i..cap].starts_with(b"\\begin{document}") {
            break;
        }
        if source[i].is_ascii() {
            clean.push(source[i] as char);
        } else {
            clean.push(' ');
        }
        i += 1;
    }

    fn read_opt_and_arg(s: &str) -> (Option<&str>, Option<&str>, usize) {
        let bytes = s.as_bytes();
        let mut p = 0usize;
        while p < bytes.len() && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        let mut opt = None;
        if p < bytes.len() && bytes[p] == b'[' {
            let start = p + 1;
            let mut depth = 1usize;
            p += 1;
            while p < bytes.len() && depth > 0 {
                match bytes[p] {
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    _ => {}
                }
                p += 1;
            }
            if depth == 0 {
                opt = Some(&s[start..p - 1]);
            }
            while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                p += 1;
            }
        }
        let mut arg = None;
        if p < bytes.len() && bytes[p] == b'{' {
            let start = p + 1;
            let mut depth = 1usize;
            p += 1;
            while p < bytes.len() && depth > 0 {
                match bytes[p] {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                p += 1;
            }
            if depth == 0 {
                arg = Some(&s[start..p - 1]);
            }
        }
        (opt, arg, p)
    }

    let has_opt = |opts: &str, needle: &str| -> bool {
        opts.split(',')
            .any(|tok| tok.trim().eq_ignore_ascii_case(needle))
    };

    let mut geom = PreambleGeometrySpec::default();
    let mut setspace_factor: Option<f64> = None;
    let bytes = clean.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() {
        if bytes[pos] != b'\\' {
            pos += 1;
            continue;
        }
        let cmd_start = pos + 1;
        let mut cmd_end = cmd_start;
        while cmd_end < bytes.len() && bytes[cmd_end].is_ascii_alphabetic() {
            cmd_end += 1;
        }
        let cmd = &clean[cmd_start..cmd_end];
        pos = cmd_end;
        match cmd {
            "documentclass" | "documentstyle" => {
                let (opt, arg, adv) = read_opt_and_arg(&clean[pos..]);
                pos += adv;
                if let Some(cls_raw) = arg {
                    let cls_lower = cls_raw
                        .trim()
                        .rsplit('/')
                        .next()
                        .unwrap_or(cls_raw.trim())
                        .to_ascii_lowercase();
                    let opts_s = opt.unwrap_or("");
                    let mut flags = eqtb.count(LAYOUT_CLASS_REG);
                    let cur_kind = flags & 0xFF;
                    if cur_kind == 2
                        && has_opt(opts_s, "preprint")
                        && !has_opt(opts_s, "reprint")
                        && !has_opt(opts_s, "twocolumn")
                    {
                        flags |= LAYOUT_FLAG_REVTEX_PREPRINT;
                        eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
                    } else if cls_lower == "aa" {
                        flags = (flags & !0xFF) | 4;
                        eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
                        if !has_opt(opts_s, "onecolumn") && !has_opt(opts_s, "referee") {
                            eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                        }
                    } else if cls_lower == "mnras" {
                        flags = (flags & !0xFF) | 10;
                        eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
                        if !has_opt(opts_s, "onecolumn") {
                            eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                        }
                    } else if cur_kind == 0 && eqtb.count(CountReg::STANDARD_CLASS) == 0 {
                        let new_kind = match cls_lower.as_str() {
                            "amsart" | "amsproc" => 5,
                            "llncs" | "lncs" => 6,
                            "svjour3" | "svjour" | "svjour2" => {
                                if has_opt(opts_s, "twocolumn") {
                                    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                                    11
                                } else {
                                    6
                                }
                            }
                            "elsarticle" | "elsart" => {
                                if has_opt(opts_s, "5p") {
                                    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                                    8
                                } else if has_opt(opts_s, "3p") {
                                    if has_opt(opts_s, "twocolumn") {
                                        eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                                    }
                                    7
                                } else if has_opt(opts_s, "1p") {
                                    9
                                } else {
                                    eqtb.set_count(CountReg::STANDARD_CLASS, 1, true);
                                    0
                                }
                            }
                            "iopart" => 12,
                            s if s.starts_with("aastex") => {
                                if has_opt(opts_s, "twocolumn") || has_opt(opts_s, "twocolappendix") {
                                    eqtb.set_count(CountReg::COLUMN_COUNT, 2, true);
                                }
                                13
                            }
                            _ => 0,
                        };
                        if new_kind != 0 {
                            flags = (flags & !0xFF) | new_kind;
                            eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
                        }
                    }
                }
            }
            "usepackage" | "RequirePackage" => {
                let (opt, arg, adv) = read_opt_and_arg(&clean[pos..]);
                pos += adv;
                let opts_s = opt.unwrap_or("");
                if let Some(pkgs_raw) = arg {
                    for single in pkgs_raw.split(',').map(|s| s.trim()) {
                        let pkg = single
                            .rsplit('/')
                            .next()
                            .unwrap_or(single)
                            .to_ascii_lowercase();
                        let pt = Scaled::from_pt_f64;
                        let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                        let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                        match pkg.as_str() {
                            "geometry" => {
                                geom.parse_opts(opts_s, pw, ph);
                            }
                            "fullpage" => {
                                if has_opt(opts_s, "cm") {
                                    set_layout_box_1col(
                                        eqtb,
                                        pw - pt(85.35826),
                                        ph - pt(115.35826),
                                        Some(pt(42.67912)),
                                    );
                                } else {
                                    set_layout_box_1col(
                                        eqtb,
                                        pw - pt(144.54),
                                        ph - pt(174.54),
                                        Some(pt(72.27)),
                                    );
                                }
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "a4wide" => {
                                set_layout_box_1col(eqtb, pt(424.58624), pt(646.0), None);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "arxiv" => {
                                set_layout_box_1col(eqtb, pt(469.755), pt(650.43), Some(pt(72.27)));
                                eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, true);
                                eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::fixed(pt(5.5)), true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "jheppub" => {
                                set_layout_box_1col(eqtb, pt(442.293), pt(604.003), None);
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(18.0), true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "jcappub" => {
                                set_layout_box_1col(eqtb, pt(440.0), pt(642.0), None);
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(21.6), true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "jmlr2e" | "jmlr" => {
                                set_layout_box_1col(eqtb, pt(433.62), pt(614.295), Some(pt(72.27)));
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG) | LAYOUT_FLAG_CUSTOM_GEOM,
                                    true,
                                );
                            }
                            "spconf" => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(506.459),
                                    pt(651.568),
                                    pt(17.072),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s == "aaai" || s.starts_with("aaai1") || s.starts_with("aaai2") => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(505.89),
                                    pt(650.43),
                                    pt(27.101),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s.starts_with("ijcai") => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(505.89),
                                    pt(650.43),
                                    pt(18.067),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s.starts_with("naacl")
                                || s.starts_with("eacl")
                                || s.starts_with("conll")
                                || s.starts_with("coling") =>
                            {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(455.244),
                                    pt(702.783),
                                    pt(17.072),
                                    Some(pt(56.9)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s.starts_with("interspeech") => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(483.697),
                                    pt(668.640),
                                    pt(28.453),
                                    Some(pt(64.0)),
                                );
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            "iccv" | "wacv" => {
                                set_layout_box_2col(
                                    eqtb,
                                    pt(496.856),
                                    pt(641.396),
                                    pt(22.584),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, pt(12.0), true);
                                eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            s if s == "nips"
                                || s.starts_with("nips_")
                                || s.starts_with("corl_")
                                || s.starts_with("neurips") =>
                            {
                                set_layout_box_1col(
                                    eqtb,
                                    pt(397.485),
                                    pt(650.43),
                                    Some(pt(72.27)),
                                );
                                eqtb.set_dimen(DimenReg::PARINDENT, Scaled::ZERO, true);
                                eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::fixed(pt(5.5)), true);
                                eqtb.set_count(
                                    LAYOUT_CLASS_REG,
                                    eqtb.count(LAYOUT_CLASS_REG)
                                        | LAYOUT_FLAG_CUSTOM_GEOM
                                        | LAYOUT_FLAG_TIMES_FONT,
                                    true,
                                );
                            }
                            "setspace" => {
                                if has_opt(opts_s, "doublespacing") {
                                    setspace_factor = Some(1.655);
                                } else if has_opt(opts_s, "onehalfspacing") {
                                    setspace_factor = Some(1.24);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
            "geometry" | "newgeometry" => {
                let (_, arg, adv) = read_opt_and_arg(&clean[pos..]);
                pos += adv;
                if let Some(cfg) = arg {
                    let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                    let ph = eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                    geom.parse_opts(cfg, pw, ph);
                }
            }
            "setlength" | "addtolength" => {
                let (_, arg1, adv1) = read_opt_and_arg(&clean[pos..]);
                pos += adv1;
                let (_, _, adv2) = read_opt_and_arg(&clean[pos..]);
                pos += adv2;
                if geom.seen {
                    if let Some(reg_name) = arg1 {
                        let rn = reg_name.trim();
                        if rn == "\\textwidth" || rn == "\\hsize" {
                            geom.tw_overridden_after = true;
                        } else if rn == "\\textheight" || rn == "\\vsize" {
                            geom.th_overridden_after = true;
                        }
                    }
                }
            }
            "onehalfspacing" => {
                setspace_factor = Some(1.24);
            }
            "doublespacing" => {
                setspace_factor = Some(1.655);
            }
            "singlespacing" => {
                setspace_factor = None;
            }
            _ => {}
        }
    }

    geom.apply(eqtb);
    if let Some(factor) = setspace_factor {
        let mut bs = eqtb.skip(SkipReg::BASELINESKIP);
        bs.width = Scaled::from_sp((bs.width.sp() as f64 * factor).round() as i32);
        eqtb.set_skip(SkipReg::BASELINESKIP, bs, true);
    }
}

/// Apply class-specific geometry (measured from pdflatex for `IEEEtran`, `revtex4-2`, `acmart`,
/// `amsart`, `llncs`, `elsarticle`, `aa`, `mnras`, `svjour3`, `iopart`, `aastex63`) and
/// `latex.ltx`'s `\begin{document}` `\columnwidth = \textwidth` synchronization so preamble
/// `\setlength{\textwidth}{...}` takes effect.
pub(in crate::engine) fn apply_begin_document_geometry(eqtb: &mut Eqtb) {
    let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
    let cls_kind = cls_flags & 0xFF;
    let custom_geom = (cls_flags & LAYOUT_FLAG_CUSTOM_GEOM) != 0;
    let pw = eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
    let cols = eqtb.count(CountReg::COLUMN_COUNT);
    let cur_full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH);

    let generic_2col_tw = pw - Scaled::from_pt_f64(97.96);
    let is_untouched_tw = (cur_full_tw - generic_2col_tw).sp().abs() <= Scaled::from_pt_int(1).sp()
        || (cur_full_tw - Scaled::from_pt_int(345)).sp().abs() <= Scaled::from_pt_int(1).sp()
        || (cur_full_tw - Scaled::from_pt_f64(347.12354)).sp().abs() <= Scaled::from_pt_int(1).sp()
        || (cur_full_tw - Scaled::from_pt_int(360)).sp().abs() <= Scaled::from_pt_int(1).sp()
        || (cur_full_tw - Scaled::from_pt_int(390)).sp().abs() <= Scaled::from_pt_int(1).sp();

    if !custom_geom && cls_kind >= 1 && is_untouched_tw {
        let pt = Scaled::from_pt_f64;
        match (cls_kind, cols >= 2) {
            (1, true) => {
                // IEEEtran.cls 2-col (measured from pdflatex): tw=516pt, cw=252pt, cs=12pt, th=696pt, ts=12pt
                set_layout_box_2col(eqtb, pt(516.0), pt(696.0), pt(12.0), Some(pt(52.68)));
                let mut ts = eqtb.skip(SkipReg::TOPSKIP);
                ts.width = pt(12.0);
                eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
                eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::new(Scaled::ZERO, pt(0.9), pt(0.45)), true);
                return;
            }
            (1, false) => {
                // IEEEtran.cls [onecolumn] (measured from pdflatex): tw=516pt, th=696pt, ts=12pt, pi=10pt
                set_layout_box_1col(eqtb, pt(516.0), pt(696.0), Some(pt(52.68)));
                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                let mut ts = eqtb.skip(SkipReg::TOPSKIP);
                ts.width = pt(12.0);
                eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
                return;
            }
            (2, true) => {
                // revtex4-2.cls 2-col (measured from pdflatex): tw=510pt, cw=246pt, cs=18pt, th=672pt, bls=11.5pt
                set_layout_box_2col(eqtb, pt(510.0), pt(672.0), pt(18.0), Some(pt(52.27)));
                if eqtb.count(CountReg::CLASS_PT) <= 10 {
                    eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(11.5)), true);
                }
                return;
            }
            (2, false) => {
                if (cls_flags & LAYOUT_FLAG_REVTEX_PREPRINT) != 0 {
                    // revtex4 [preprint] (measured from pdflatex): tw=468pt, th=665.5pt, pi=15pt, bls=21pt
                    set_layout_box_1col(eqtb, pt(468.0), pt(665.5), Some(pt(56.0)));
                    eqtb.set_dimen(DimenReg::PARINDENT, pt(15.0), true);
                    eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(21.0)), true);
                } else {
                    // revtex4 [onecolumn] (measured from pdflatex): tw=510pt, th=672pt, pi=10pt, bls=11.5pt
                    set_layout_box_1col(eqtb, pt(510.0), pt(672.0), Some(pt(52.27)));
                    eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                    if eqtb.count(CountReg::CLASS_PT) <= 10 {
                        eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(11.5)), true);
                    }
                }
                return;
            }
            (3, true) => {
                // acmart.cls sigplan (measured from pdflatex): tw=505.89pt, cw=240.945pt, cs=24pt, th=646pt
                set_layout_box_2col(eqtb, pt(505.89), pt(646.0), pt(24.0), Some(pt(72.27)));
                return;
            }
            (4, true) => {
                // aa.cls (Astronomy & Astrophysics, measured from pdflatex): tw=523.53pt, cw=256.07pt, cs=11.38pt, th=705pt, bls=11pt
                set_layout_box_2col(eqtb, pt(523.531), pt(705.0), pt(11.381), Some(pt(52.0)));
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(11.0)), true);
                return;
            }
            (5, _) => {
                // amsart.cls (measured from pdflatex): tw=360pt, th=584pt, pi=12pt, bls=12/13/14pt, \raggedbottom
                set_layout_box_1col(eqtb, pt(360.0), pt(584.0), None);
                eqtb.set_dimen(DimenReg::PARINDENT, pt(12.0), true);
                eqtb.set_count(CountReg::FLUSH_BOTTOM, 0, true);
                let bls = match eqtb.count(CountReg::CLASS_PT) {
                    11 => 13.0,
                    12 => 14.0,
                    _ => 12.0,
                };
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(bls)), true);
                return;
            }
            (6, _) => {
                // llncs.cls (measured from pdflatex): tw=347.124pt, th=549.138pt, pi=15pt, \raggedbottom
                set_layout_box_1col(eqtb, pt(347.12354), pt(549.13828), None);
                eqtb.set_dimen(DimenReg::PARINDENT, pt(15.0), true);
                eqtb.set_count(CountReg::FLUSH_BOTTOM, 0, true);
                return;
            }
            (7, true) => {
                // elsarticle [3p,twocolumn] (measured from pdflatex): tw=468pt, cw=222pt, cs=24pt, th=622pt
                set_layout_box_2col(eqtb, pt(468.0), pt(622.0), pt(24.0), None);
                eqtb.set_dimen(DimenReg::PARINDENT, pt(10.0), true);
                return;
            }
            (7, false) => {
                // elsarticle [3p] (measured from pdflatex): tw=468pt, th=622pt
                set_layout_box_1col(eqtb, pt(468.0), pt(622.0), None);
                return;
            }
            (8, _) => {
                // elsarticle [5p] (measured from pdflatex): tw=522pt, cw=252pt, cs=18pt, th=682pt
                set_layout_box_2col(eqtb, pt(522.0), pt(682.0), pt(18.0), None);
                return;
            }
            (9, _) => {
                // elsarticle [1p] (measured from pdflatex): tw=384pt, th=562pt
                set_layout_box_1col(eqtb, pt(384.0), pt(562.0), None);
                return;
            }
            (10, true) => {
                // mnras.cls 2-col: tw=504pt, cw=240pt, cs=24pt, th=682pt
                set_layout_box_2col(eqtb, pt(504.0), pt(682.0), pt(24.0), Some(pt(56.0)));
                return;
            }
            (11, true) => {
                // svjour3 [twocolumn] (measured from pdflatex): tw=495pt, cw=238.96pt, cs=17.07pt, th=665.79pt, bls=12.5pt
                set_layout_box_2col(eqtb, pt(495.0), pt(665.794), pt(17.072), None);
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(12.5)), true);
                return;
            }
            (12, _) => {
                // iopart.cls (measured from pdflatex): tw=446.4pt, th=672pt
                set_layout_box_1col(eqtb, pt(446.4), pt(672.0), None);
                return;
            }
            (13, true) => {
                // aastex63 [twocolumn]: tw=513.12pt, cs=28.58pt, th=657.32pt, bls=12.5pt
                set_layout_box_2col(eqtb, pt(513.117), pt(657.319), pt(28.584), None);
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(12.5)), true);
                return;
            }
            (13, false) => {
                // aastex63 1-col (measured from pdflatex): tw=513.12pt, th=657.32pt, bls=12.5pt
                set_layout_box_1col(eqtb, pt(513.117), pt(657.319), None);
                eqtb.set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(pt(12.5)), true);
                return;
            }
            _ => {}
        }
    }

    // latex.ltx `\document`: sync `\columnwidth` and `\hsize` from `\textwidth` if the preamble
    // changed `\textwidth` (`\setlength{\textwidth}{...}`), and apply preamble `\oddsidemargin` / `\topmargin`.
    if cur_full_tw.sp() > 0 {
        let cs = eqtb.dimen(DimenReg::COLUMN_SEP);
        let target_hsize = if cols >= 2 {
            Scaled::from_sp(((cur_full_tw - cs).sp()).max(1) / 2)
        } else {
            cur_full_tw
        };
        let prev_hsize = eqtb.dimen(DimenReg::HSIZE);
        if (target_hsize - prev_hsize).sp().abs() > 4 {
            eqtb.set_dimen(DimenReg::HSIZE, target_hsize, true);
            eqtb.set_dimen(DimenReg::COLUMNWIDTH, target_hsize, true);
            let odd_m = eqtb.dimen(DimenReg::LATEX_ODDSIDEMARGIN);
            if odd_m.sp() != 0 {
                eqtb.set_dimen(
                    DimenReg::HOFFSET,
                    (Scaled::from_pt_f64(72.27) + odd_m).max(Scaled::from_pt_int(18)),
                    true,
                );
            } else if pw > cur_full_tw {
                eqtb.set_dimen(
                    DimenReg::HOFFSET,
                    Scaled::from_sp((pw.sp() - cur_full_tw.sp()) / 2),
                    true,
                );
            }
        } else {
            eqtb.set_dimen(DimenReg::COLUMNWIDTH, prev_hsize, true);
            let odd_m = eqtb.dimen(DimenReg::LATEX_ODDSIDEMARGIN);
            if odd_m.sp() != 0 {
                eqtb.set_dimen(
                    DimenReg::HOFFSET,
                    (Scaled::from_pt_f64(72.27) + odd_m).max(Scaled::from_pt_int(18)),
                    true,
                );
            }
        }
    }
    let top_m = eqtb.dimen(DimenReg::LATEX_TOPMARGIN);
    if top_m.sp() != 0 {
        let hh = eqtb.dimen(DimenReg::LATEX_HEADHEIGHT);
        let hs = eqtb.dimen(DimenReg::LATEX_HEADSEP);
        let head = if (hh + hs).sp() > 0 {
            hh + hs
        } else {
            Scaled::from_pt_int(37)
        };
        eqtb.set_dimen(
            DimenReg::VOFFSET,
            (Scaled::from_pt_f64(72.27) + top_m + head).max(Scaled::from_pt_int(18)),
            true,
        );
    }
}
