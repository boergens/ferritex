pub mod pfb;
pub mod vf;

use std::collections::HashMap;
use std::sync::Arc;

use ferritex_core::{FontKey, FontSlotDescriptor, FontStyle, GlueSpec, Scaled};
use ferritex_vfs::VirtualFileSystem;

pub use pfb::ParsedPfb;
pub use vf::{VfOp, VirtualFont};

#[derive(Clone, Debug)]
pub enum TfmError {
    TooShort,
    InvalidHeader(&'static str),
    LengthMismatch { expected_words: usize, actual_words: usize },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RawCharInfo {
    pub width_idx: u8,
    pub height_idx: u8,
    pub depth_idx: u8,
    pub italic_idx: u8,
    pub tag: u8,
    pub remainder: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LigKernAction {
    Ligature { result_char: u8, keep_left: bool, keep_right: bool },
    Kern(i32), // fix_word (`design_size * 2^-20`)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GlyphMetrics {
    pub width: Scaled,
    pub height: Scaled,
    pub depth: Scaled,
    pub italic: Scaled,
}

/// Parsed Knuth `.tfm` (TeX Font Metric) table.
/// Supports exact glyph bounding boxes, ligature programs (`fi`, `fl`, `ff`, `--`, `---`),
/// pairwise kerns, and font parameters (`space`, `stretch`, `shrink`, `x_height`, `quad`).
#[derive(Clone, Debug)]
pub struct TfmFont {
    pub name: String,
    pub checksum: u32,
    pub design_size_fix: i32,
    pub bc: u8,
    pub ec: u8,
    char_info: Vec<RawCharInfo>,
    widths: Vec<i32>,
    heights: Vec<i32>,
    depths: Vec<i32>,
    italics: Vec<i32>,
    lig_kern_map: HashMap<(u8, u8), LigKernAction>,
    params: Vec<i32>,
}

impl TfmFont {
    #[inline]
    fn read_u16_be(bytes: &[u8], offset: usize) -> u16 {
        u16::from_be_bytes([bytes[offset], bytes[offset + 1]])
    }

    #[inline]
    fn read_i32_be(bytes: &[u8], word_idx: usize) -> i32 {
        let o = word_idx * 4;
        i32::from_be_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]])
    }

    #[inline]
    fn read_u32_be(bytes: &[u8], word_idx: usize) -> u32 {
        Self::read_i32_be(bytes, word_idx) as u32
    }

    /// Parse a binary `.tfm` file according to Knuth's TeX: The Program §540–547.
    pub fn parse(name: impl Into<String>, bytes: &[u8]) -> Result<Self, TfmError> {
        if bytes.len() < 24 {
            return Err(TfmError::TooShort);
        }
        let lf = Self::read_u16_be(bytes, 0) as usize;
        let lh = Self::read_u16_be(bytes, 2) as usize;
        let bc = Self::read_u16_be(bytes, 4) as usize;
        let ec = Self::read_u16_be(bytes, 6) as usize;
        let nw = Self::read_u16_be(bytes, 8) as usize;
        let nh = Self::read_u16_be(bytes, 10) as usize;
        let nd = Self::read_u16_be(bytes, 12) as usize;
        let ni = Self::read_u16_be(bytes, 14) as usize;
        let nl = Self::read_u16_be(bytes, 16) as usize;
        let nk = Self::read_u16_be(bytes, 18) as usize;
        let ne = Self::read_u16_be(bytes, 20) as usize;
        let np = Self::read_u16_be(bytes, 22) as usize;

        if lh < 2 || bc > ec + 1 || ec > 255 {
            return Err(TfmError::InvalidHeader("invalid bc/ec/lh bounds"));
        }
        let char_count = if bc <= ec { ec - bc + 1 } else { 0 };
        let expected_lf = 6 + lh + char_count + nw + nh + nd + ni + nl + nk + ne + np;
        if lf != expected_lf || bytes.len() < lf * 4 {
            return Err(TfmError::LengthMismatch {
                expected_words: expected_lf,
                actual_words: bytes.len() / 4,
            });
        }

        let mut cursor = 6;
        let checksum = Self::read_u32_be(bytes, cursor);
        let design_size_fix = Self::read_i32_be(bytes, cursor + 1);
        cursor += lh;

        let mut char_info = Vec::with_capacity(char_count);
        for i in 0..char_count {
            let w = Self::read_u32_be(bytes, cursor + i);
            let b0 = ((w >> 24) & 0xff) as u8;
            let b1 = ((w >> 16) & 0xff) as u8;
            let b2 = ((w >> 8) & 0xff) as u8;
            let b3 = (w & 0xff) as u8;
            char_info.push(RawCharInfo {
                width_idx: b0,
                height_idx: b1 >> 4,
                depth_idx: b1 & 0x0f,
                italic_idx: b2 >> 2,
                tag: b2 & 0x03,
                remainder: b3,
            });
        }
        cursor += char_count;

        let read_vec = |start: usize, count: usize| -> Vec<i32> {
            (0..count).map(|i| Self::read_i32_be(bytes, start + i)).collect()
        };

        let widths = read_vec(cursor, nw);
        cursor += nw;
        let heights = read_vec(cursor, nh);
        cursor += nh;
        let depths = read_vec(cursor, nd);
        cursor += nd;
        let italics = read_vec(cursor, ni);
        cursor += ni;
        let lig_kern_raw: Vec<u32> = (0..nl).map(|i| Self::read_u32_be(bytes, cursor + i)).collect();
        cursor += nl;
        let kerns = read_vec(cursor, nk);
        cursor += nk;
        cursor += ne; // extensible recipes
        let params = read_vec(cursor, np);

        // Pre-compile ligature/kerning programs into O(1) lookup pairs
        let mut lig_kern_map = HashMap::new();
        for (offset, ci) in char_info.iter().enumerate() {
            if ci.tag != 1 || ci.width_idx == 0 {
                continue;
            }
            let left_ch = (bc + offset) as u8;
            let mut step_idx = ci.remainder as usize;
            if step_idx >= lig_kern_raw.len() {
                continue;
            }
            // Handle indirect start instruction (`skip_byte > 128`)
            let first = lig_kern_raw[step_idx];
            if ((first >> 24) & 0xff) > 128 {
                let hi = ((first >> 8) & 0xff) as usize;
                let lo = (first & 0xff) as usize;
                step_idx = 256 * hi + lo;
            }
            let mut safety = 0usize;
            while step_idx < lig_kern_raw.len() && safety < 512 {
                safety += 1;
                let instr = lig_kern_raw[step_idx];
                let skip_byte = ((instr >> 24) & 0xff) as u8;
                let next_char = ((instr >> 16) & 0xff) as u8;
                let op_byte = ((instr >> 8) & 0xff) as u8;
                let rem_byte = (instr & 0xff) as u8;

                if skip_byte <= 128 {
                    if op_byte >= 128 {
                        let kern_idx = 256 * ((op_byte - 128) as usize) + (rem_byte as usize);
                        if let Some(&k) = kerns.get(kern_idx) {
                            lig_kern_map
                                .entry((left_ch, next_char))
                                .or_insert(LigKernAction::Kern(k));
                        }
                    } else {
                        let b = op_byte & 0x03;
                        let keep_left = (b & 0x02) != 0;
                        let keep_right = (b & 0x01) != 0;
                        lig_kern_map.entry((left_ch, next_char)).or_insert(
                            LigKernAction::Ligature {
                                result_char: rem_byte,
                                keep_left,
                                keep_right,
                            },
                        );
                    }
                }
                if skip_byte >= 128 {
                    break;
                }
                step_idx += 1 + (skip_byte as usize);
            }
        }

        Ok(Self {
            name: name.into(),
            checksum,
            design_size_fix,
            bc: bc as u8,
            ec: ec as u8,
            char_info,
            widths,
            heights,
            depths,
            italics,
            lig_kern_map,
            params,
        })
    }

    /// Builtin proportional Computer Modern fallback metrics so pure WASM environments
    /// work cleanly even before `.tfm` bundles are loaded.
    pub fn builtin_fallback(style: FontStyle) -> Self {
        let one = 1 << 20; // 1.0 em in fix_word
        let is_mono = matches!(style, FontStyle::Typewriter);
        let is_bold = matches!(style, FontStyle::Bold | FontStyle::BoldItalic);
        let weight_scale = if is_bold { 1.12 } else { 1.0 };

        let mut widths = vec![0i32];
        let mut char_info = Vec::with_capacity(128);
        let heights = vec![
            0,
            (0.43055 * one as f64) as i32, // x-height
            (0.68333 * one as f64) as i32, // cap/ascender height
            (0.75 * one as f64) as i32,    // tall symbols
        ];
        let depths = vec![
            0,
            (0.19444 * one as f64) as i32, // descender depth (g, p, q, y)
            (0.25 * one as f64) as i32,    // parens / brackets
        ];
        let italics = vec![
            0,
            if matches!(
                style,
                FontStyle::Italic | FontStyle::BoldItalic | FontStyle::MathItalic
            ) {
                (0.05 * one as f64) as i32
            } else {
                0
            },
        ];

        for ch_code in 0u8..=127u8 {
            let ch = ch_code as char;
            let em_frac = if is_mono {
                0.525
            } else {
                match ch {
                    'i' | 'l' | '!' | '.' | ',' | ':' | ';' | '\'' | '`' => 0.278,
                    'j' | 'I' | '(' | ')' | '[' | ']' => 0.333,
                    'f' | 't' | 'r' | '-' => 0.389,
                    's' | 'z' | 'c' | 'e' | 'a' => 0.444,
                    'b' | 'd' | 'g' | 'h' | 'k' | 'n' | 'o' | 'p' | 'q' | 'u' | 'v' | 'x'
                    | 'y' | '0'..='9' => 0.500,
                    'm' | 'M' => 0.833,
                    'w' | 'W' => 0.722,
                    'A'..='Z' => 0.680,
                    '+' | '=' | '<' | '>' => 0.778,
                    _ => 0.500,
                }
            };
            let w_fix = ((em_frac * weight_scale) * (one as f64)).round() as i32;
            let w_idx = widths.len() as u8;
            widths.push(w_fix);

            let h_idx = match ch {
                '(' | ')' | '[' | ']' | '{' | '}' | '/' => 3,
                'A'..='Z' | '0'..='9' | 'b' | 'd' | 'f' | 'h' | 'k' | 'l' | 't' | '?' | '!' => 2,
                _ => 1,
            };
            let d_idx = match ch {
                'g' | 'j' | 'p' | 'q' | 'y' => 1,
                '(' | ')' | '[' | ']' | '{' | '}' => 2,
                _ => 0,
            };
            char_info.push(RawCharInfo {
                width_idx: w_idx,
                height_idx: h_idx,
                depth_idx: d_idx,
                italic_idx: 1,
                tag: 0,
                remainder: 0,
            });
        }

        let params = vec![
            0,                              // slant
            (0.33333 * one as f64) as i32,  // space
            (0.16667 * one as f64) as i32,  // space_stretch
            (0.11111 * one as f64) as i32,  // space_shrink
            (0.43055 * one as f64) as i32,  // x_height
            one,                            // quad (1em)
            (0.11111 * one as f64) as i32,  // extra_space
        ];

        Self {
            name: format!("builtin-{style:?}"),
            checksum: 0,
            design_size_fix: 10 * one,
            bc: 0,
            ec: 127,
            char_info,
            widths,
            heights,
            depths,
            italics,
            lig_kern_map: HashMap::new(),
            params,
        }
    }

    #[inline]
    pub fn glyph_metrics(&self, code: u8, at_size: Scaled) -> GlyphMetrics {
        if code < self.bc || code > self.ec {
            return GlyphMetrics {
                width: Scaled::from_tfm_fix_word(1 << 19, at_size),
                height: Scaled::from_tfm_fix_word((0.68 * (1 << 20) as f64) as i32, at_size),
                depth: Scaled::ZERO,
                italic: Scaled::ZERO,
            };
        }
        let ci = self.char_info[(code - self.bc) as usize];
        let w = *self.widths.get(ci.width_idx as usize).unwrap_or(&0);
        let h = *self.heights.get(ci.height_idx as usize).unwrap_or(&0);
        let d = *self.depths.get(ci.depth_idx as usize).unwrap_or(&0);
        let it = *self.italics.get(ci.italic_idx as usize).unwrap_or(&0);
        GlyphMetrics {
            width: Scaled::from_tfm_fix_word(w, at_size),
            height: Scaled::from_tfm_fix_word(h, at_size),
            depth: Scaled::from_tfm_fix_word(d, at_size),
            italic: Scaled::from_tfm_fix_word(it, at_size),
        }
    }

    #[inline]
    pub fn lig_kern(&self, left: u8, right: u8, at_size: Scaled) -> Option<ResolvedLigKern> {
        match self.lig_kern_map.get(&(left, right))? {
            LigKernAction::Ligature {
                result_char,
                keep_left,
                keep_right,
            } => Some(ResolvedLigKern::Ligature {
                result_char: *result_char,
                keep_left: *keep_left,
                keep_right: *keep_right,
            }),
            LigKernAction::Kern(fix) => {
                Some(ResolvedLigKern::Kern(Scaled::from_tfm_fix_word(*fix, at_size)))
            }
        }
    }

    #[inline]
    pub fn space_glue(&self, at_size: Scaled) -> GlueSpec {
        let sp = *self.params.get(1).unwrap_or(&(349_525));
        let st = *self.params.get(2).unwrap_or(&(174_763));
        let sh = *self.params.get(3).unwrap_or(&(116_508));
        GlueSpec::new(
            Scaled::from_tfm_fix_word(sp, at_size),
            Scaled::from_tfm_fix_word(st, at_size),
            Scaled::from_tfm_fix_word(sh, at_size),
        )
    }

    #[inline]
    pub fn quad(&self, at_size: Scaled) -> Scaled {
        let q = *self.params.get(5).unwrap_or(&(1 << 20));
        Scaled::from_tfm_fix_word(q, at_size)
    }

    #[inline]
    pub fn x_height(&self, at_size: Scaled) -> Scaled {
        let xh = *self.params.get(4).unwrap_or(&(451_465));
        Scaled::from_tfm_fix_word(xh, at_size)
    }

    #[inline]
    pub fn design_size(&self) -> Scaled {
        Scaled::from_sp((self.design_size_fix as i64 * 65_536 / (1 << 20)) as i32)
    }

    /// 1-based `\fontdimen` parameter (`1` = slant, `2` = space, `3` = stretch, `4` = shrink, `5` = x_height, `6` = quad).
    #[inline]
    pub fn font_dimen(&self, one_based_idx: usize, at_size: Scaled) -> Scaled {
        if one_based_idx == 0 {
            return Scaled::ZERO;
        }
        let fix = *self.params.get(one_based_idx - 1).unwrap_or(&0);
        if one_based_idx == 1 {
            // Slant is unscaled points per pt (`fix_word >> 4` -> sp)
            Scaled::from_sp(fix >> 4)
        } else {
            Scaled::from_tfm_fix_word(fix, at_size)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolvedLigKern {
    Ligature {
        result_char: u8,
        keep_left: bool,
        keep_right: bool,
    },
    Kern(Scaled),
}

/// Manages loaded Computer Modern / TeX Live `.tfm` fonts (both standard 8 styles and
/// dynamically declared `\font\tenrm=cmr10` slots) with automatic WASM fallback.
#[derive(Clone, Debug)]
pub struct FontSystem {
    fonts: [Arc<TfmFont>; 8],
    dynamic_tfms: Vec<Arc<TfmFont>>,
    virtual_fonts: HashMap<u16, Arc<VirtualFont>>,
    slots: Vec<FontSlotDescriptor>,
    pub loaded_real_tfms: usize,
    pub loaded_virtual_fonts: usize,
}

impl FontSystem {
    pub fn load_from_vfs(vfs: &dyn VirtualFileSystem) -> Self {
        let mapping = [
            (FontStyle::Roman, "cmr10"),
            (FontStyle::Bold, "cmbx10"),
            (FontStyle::Italic, "cmti10"),
            (FontStyle::BoldItalic, "cmbxti10"),
            (FontStyle::Typewriter, "cmtt10"),
            (FontStyle::MathItalic, "cmmi10"),
            (FontStyle::MathSymbol, "cmsy10"),
            (FontStyle::MathExtension, "cmex10"),
        ];

        let mut loaded_real_tfms = 0usize;
        let mut slots = Vec::with_capacity(16);
        let mut dynamic_tfms = Vec::with_capacity(16);

        let fonts = mapping.map(|(style, tfm_name)| {
            let arc = if let Some(bytes) = vfs.read_tfm(tfm_name) {
                if let Ok(parsed) = TfmFont::parse(tfm_name, &bytes) {
                    loaded_real_tfms += 1;
                    Arc::new(parsed)
                } else {
                    Arc::new(TfmFont::builtin_fallback(style))
                }
            } else {
                Arc::new(TfmFont::builtin_fallback(style))
            };
            let ds = arc.design_size();
            slots.push(FontSlotDescriptor {
                tfm_name: tfm_name.to_string(),
                style,
                at_size: ds,
                skewchar: -1,
            });
            dynamic_tfms.push(Arc::clone(&arc));
            arc
        });

        Self {
            fonts,
            dynamic_tfms,
            virtual_fonts: HashMap::new(),
            slots,
            loaded_real_tfms,
            loaded_virtual_fonts: 0,
        }
    }

    pub fn restore_slots(&mut self, saved_slots: Vec<FontSlotDescriptor>, vfs: &dyn VirtualFileSystem) {
        self.slots.clear();
        self.dynamic_tfms.clear();
        self.virtual_fonts.clear();
        self.loaded_virtual_fonts = 0;
        for (idx, desc) in saved_slots.into_iter().enumerate() {
            let tfm_arc = if let Some(bytes) = vfs.read_tfm(&desc.tfm_name) {
                TfmFont::parse(&desc.tfm_name, &bytes)
                    .map(Arc::new)
                    .unwrap_or_else(|_| Arc::clone(&self.fonts[desc.style as usize]))
            } else {
                Arc::clone(&self.fonts[desc.style as usize])
            };
            if let Some(vf_bytes) = vfs.read_vf(&desc.tfm_name) {
                if let Ok(vf) = VirtualFont::parse(&desc.tfm_name, &vf_bytes) {
                    self.virtual_fonts.insert(idx as u16, Arc::new(vf));
                    self.loaded_virtual_fonts += 1;
                }
            }
            self.dynamic_tfms.push(tfm_arc);
            self.slots.push(desc);
        }
    }

    pub fn slots(&self) -> &[FontSlotDescriptor] {
        &self.slots
    }

    /// Load a `\font\cs=<tfm_name> [at <dimen> | scaled <int>]` declaration and return its slot ID.
    pub fn declare_font(
        &mut self,
        tfm_name: &str,
        at_size_opt: Option<Scaled>,
        scaled_permille: Option<i32>,
        vfs: &dyn VirtualFileSystem,
    ) -> (u16, FontKey) {
        let clean = tfm_name.trim().trim_end_matches(".tfm");
        let style = infer_style_from_tfm_name(clean);
        let tfm_arc = if let Some(bytes) = vfs.read_tfm(clean) {
            if let Ok(parsed) = TfmFont::parse(clean, &bytes) {
                self.loaded_real_tfms += 1;
                Arc::new(parsed)
            } else {
                Arc::clone(&self.fonts[style as usize])
            }
        } else {
            Arc::clone(&self.fonts[style as usize])
        };

        let base_design = tfm_arc.design_size();
        let at_size = if let Some(at) = at_size_opt {
            at
        } else if let Some(scale) = scaled_permille {
            Scaled::xn_over_d(base_design.sp(), scale as i64, 1000)
        } else {
            base_design
        };

        let id = self.slots.len() as u16;
        if let Some(vf_bytes) = vfs.read_vf(clean) {
            if let Ok(vf) = VirtualFont::parse(clean, &vf_bytes) {
                self.virtual_fonts.insert(id, Arc::new(vf));
                self.loaded_virtual_fonts += 1;
            }
        }
        self.slots.push(FontSlotDescriptor {
            tfm_name: clean.to_string(),
            style,
            at_size,
            skewchar: -1,
        });
        self.dynamic_tfms.push(tfm_arc);
        (
            id,
            FontKey {
                style,
                size_sp: at_size,
                tfm_id: id,
                expand_permille: 0,
            },
        )
    }

    pub fn virtual_font(&self, slot_id: u16) -> Option<&VirtualFont> {
        self.virtual_fonts.get(&slot_id).map(|a| a.as_ref())
    }

    pub fn slot_font_key(&self, slot_id: u16) -> FontKey {
        if let Some(desc) = self.slots.get(slot_id as usize) {
            FontKey {
                style: desc.style,
                size_sp: desc.at_size,
                tfm_id: slot_id,
                expand_permille: 0,
            }
        } else {
            FontKey::default()
        }
    }

    pub fn set_skewchar(&mut self, slot_id: u16, skew: i32) {
        if let Some(desc) = self.slots.get_mut(slot_id as usize) {
            desc.skewchar = skew;
        }
    }

    pub fn skewchar(&self, slot_id: u16) -> i32 {
        self.slots
            .get(slot_id as usize)
            .map(|d| d.skewchar)
            .unwrap_or(-1)
    }

    pub fn slot_tfm_name(&self, slot_id: u16) -> &str {
        self.slots
            .get(slot_id as usize)
            .map(|d| d.tfm_name.as_str())
            .unwrap_or("nullfont")
    }

    /// Switches standard text slots (`Roman`, `Bold`, `Italic`, `BoldItalic`) to Adobe Times
    /// Virtual Fonts (`ptmr7t.vf`, `ptmb7t.vf`, `ptmri7t.vf`, `ptmbi7t.vf`) when available in `vfs`.
    pub fn activate_times_virtual_fonts(&mut self, vfs: &dyn VirtualFileSystem) {
        let targets = [
            (FontStyle::Roman, "ptmr7t"),
            (FontStyle::Bold, "ptmb7t"),
            (FontStyle::Italic, "ptmri7t"),
            (FontStyle::BoldItalic, "ptmbi7t"),
        ];
        for (style, vf_name) in targets {
            let idx = style as usize;
            if let Some(tfm_bytes) = vfs.read_tfm(vf_name) {
                if let Ok(parsed) = TfmFont::parse(vf_name, &tfm_bytes) {
                    let arc = Arc::new(parsed);
                    self.fonts[idx] = Arc::clone(&arc);
                    if idx < self.dynamic_tfms.len() {
                        self.dynamic_tfms[idx] = Arc::clone(&arc);
                    }
                    if idx < self.slots.len() {
                        self.slots[idx].tfm_name = vf_name.to_string();
                    }
                    if let Some(vf_bytes) = vfs.read_vf(vf_name) {
                        if let Ok(vf) = VirtualFont::parse(vf_name, &vf_bytes) {
                            self.virtual_fonts.insert(idx as u16, Arc::new(vf));
                            self.loaded_virtual_fonts += 1;
                        }
                    }
                }
            }
        }
    }

    #[inline]
    pub fn tfm(&self, style: FontStyle) -> &TfmFont {
        &self.fonts[style as usize]
    }

    #[inline]
    pub fn tfm_for_key(&self, key: FontKey) -> &TfmFont {
        self.dynamic_tfms
            .get(key.tfm_id as usize)
            .map(|a| a.as_ref())
            .unwrap_or_else(|| &self.fonts[key.style as usize])
    }

    #[inline]
    pub fn glyph(&self, key: FontKey, code: u8) -> GlyphMetrics {
        self.tfm_for_key(key).glyph_metrics(code, key.size_sp)
    }

    #[inline]
    pub fn space_glue(&self, key: FontKey) -> GlueSpec {
        self.tfm_for_key(key).space_glue(key.size_sp)
    }

    #[inline]
    pub fn em_quad(&self, key: FontKey) -> Scaled {
        self.tfm_for_key(key).quad(key.size_sp)
    }

    #[inline]
    pub fn ex_height(&self, key: FontKey) -> Scaled {
        self.tfm_for_key(key).x_height(key.size_sp)
    }
}

fn infer_style_from_tfm_name(name: &str) -> FontStyle {
    let n = name.to_ascii_lowercase();
    if n.contains("bxti") || n.contains("bi") {
        FontStyle::BoldItalic
    } else if n.contains("bx")
        || n.contains("bf")
        || n.contains("ptmb")
        || n.contains("mib")
        || n.contains("bsy")
    {
        FontStyle::Bold
    } else if n.contains("ti") || n.contains("ri") || n.contains("sl") {
        FontStyle::Italic
    } else if n.contains("tt") || n.contains("pcr") {
        FontStyle::Typewriter
    } else if n.contains("mi") {
        FontStyle::MathItalic
    } else if n.contains("sy") {
        FontStyle::MathSymbol
    } else if n.contains("ex") {
        FontStyle::MathExtension
    } else {
        FontStyle::Roman
    }
}

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod tests {
    use super::*;
    use ferritex_vfs::native::NativeVfs;

    #[test]
    fn parses_real_texlive_cmr10_tfm() {
        let vfs = NativeVfs::new(".");
        let fs = FontSystem::load_from_vfs(&vfs);
        assert!(
            fs.loaded_real_tfms >= 7,
            "expected real TeX Live .tfm fonts, got {}",
            fs.loaded_real_tfms
        );
        let key = FontKey::styled(FontStyle::Roman, Scaled::from_pt_int(10));
        let m_cap_a = fs.glyph(key, b'A');
        let m_low_i = fs.glyph(key, b'i');
        // In cmr10 at 10pt, 'A' is ~7.5pt wide (491520 sp) and 'i' is ~2.78pt wide (182044 sp)
        assert!(m_cap_a.width > m_low_i.width);
        assert!(m_cap_a.height > Scaled::from_pt_int(6));

        // Verify real cmr10 ligature program (`f` + `i` -> oct 014 = 12) and kerning (`A` + `V` < 0)
        let fi = fs.tfm(FontStyle::Roman).lig_kern(b'f', b'i', key.size_sp);
        assert!(matches!(
            fi,
            Some(ResolvedLigKern::Ligature {
                result_char: 12,
                ..
            })
        ));
        let av = fs.tfm(FontStyle::Roman).lig_kern(b'A', b'V', key.size_sp);
        match av {
            Some(ResolvedLigKern::Kern(k)) => assert!(k.sp() < 0, "expected negative AV kern"),
            other => panic!("expected negative kern for AV, got {other:?}"),
        }
    }

    #[test]
    fn parses_real_texlive_ptmr7t_virtual_font_and_cmr10_pfb() {
        let vfs = NativeVfs::new(".");
        let mut fs = FontSystem::load_from_vfs(&vfs);
        let (slot, fkey) = fs.declare_font("ptmr7t", Some(Scaled::from_pt_int(10)), None, &vfs);
        let vf = fs.virtual_font(slot).expect("expected ptmr7t.vf to load via ls-R");
        assert!(!vf.subfonts.is_empty());
        // Expand 'A' (65) via virtual font mini-DVI subroutine!
        let ops = vf
            .expand_char(b'A', fkey.size_sp, |sub_tfm, sz, ch| {
                if let Some(tb) = vfs.read_tfm(sub_tfm) {
                    if let Ok(t) = TfmFont::parse(sub_tfm, &tb) {
                        return t.glyph_metrics(ch, sz).width;
                    }
                }
                Scaled::from_pt_int(5)
            })
            .expect("expected VF packet for 'A'");
        assert!(!ops.is_empty());

        // Verify Type1 `.pfb` segment stripper on `cmr10.pfb` via `pdftex.map`
        let (ps_name, pfb_bytes) = vfs
            .read_pfb_for_tfm("cmr10")
            .expect("expected cmr10.pfb via pdftex.map");
        assert_eq!(ps_name, "CMR10");
        let parsed_pfb = ParsedPfb::parse(&pfb_bytes).expect("parse cmr10.pfb");
        assert!(parsed_pfb.length1 > 1000 && parsed_pfb.length2 > 10_000);
    }
}
