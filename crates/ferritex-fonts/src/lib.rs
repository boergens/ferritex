pub mod pfb;
pub mod vf;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use ferritex_core::{FontKey, FontSlotDescriptor, FontStyle, GlueSpec, Scaled};
use ferritex_vfs::VirtualFileSystem;

pub use pfb::ParsedPfb;
pub use vf::{VfOp, VirtualFont};

/// Why a `.tfm` file was rejected. The checks are those of TeX's `read_font_info`
/// (TeX: The Program §560–575), so a file TeX would call "Bad metric (TFM) file" is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TfmError {
    TooShort,
    InvalidHeader(&'static str),
    LengthMismatch {
        expected_words: usize,
        actual_words: usize,
    },
    /// A `char_info` word of character `char_code` is inconsistent.
    BadCharInfo {
        char_code: u8,
        reason: &'static str,
    },
    /// A dimension is not a valid `fix_word` (absolute value 16 or more).
    BadFixWord {
        table: &'static str,
        index: usize,
    },
    /// Ligature/kern instruction `index` is inconsistent.
    BadLigKern {
        index: usize,
        reason: &'static str,
    },
    /// Extensible recipe `index` names a character that does not exist.
    BadExtensible {
        index: usize,
    },
    /// The next-larger chain starting at `char_code` loops.
    CharListCycle {
        char_code: u8,
    },
}

impl core::fmt::Display for TfmError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooShort => write!(f, "file is too short for a TFM header"),
            Self::InvalidHeader(why) => write!(f, "invalid header: {why}"),
            Self::LengthMismatch {
                expected_words,
                actual_words,
            } => write!(
                f,
                "length mismatch: header implies {expected_words} words, file has {actual_words}"
            ),
            Self::BadCharInfo { char_code, reason } => {
                write!(f, "character {char_code}: {reason}")
            }
            Self::BadFixWord { table, index } => {
                write!(f, "{table}[{index}] is not a valid fix_word")
            }
            Self::BadLigKern { index, reason } => {
                write!(f, "lig/kern instruction {index}: {reason}")
            }
            Self::BadExtensible { index } => {
                write!(f, "extensible recipe {index} uses a nonexistent character")
            }
            Self::CharListCycle { char_code } => {
                write!(f, "next-larger chain of character {char_code} is cyclic")
            }
        }
    }
}

impl std::error::Error for TfmError {}

/// Pieces of an extensible delimiter (`TFM` `exten` entry): optional top, middle and bottom
/// pieces and the repeatable piece, as character codes of the same font.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExtensibleRecipe {
    pub top: Option<u8>,
    pub mid: Option<u8>,
    pub bot: Option<u8>,
    pub rep: u8,
}

/// `.tfm` / `.vf` loading problem recorded by [`FontSystem`]. The font system substitutes a
/// fallback and carries on; whether to report or abort is the caller's decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontLoadIssue {
    /// No `.tfm` file was found; built-in fallback metrics were used.
    MissingTfm { font: String },
    /// The `.tfm` file was rejected; built-in fallback metrics were used.
    BadTfm { font: String, error: TfmError },
    /// The `.vf` file was rejected; the font is used without its virtual-font packets.
    BadVf { font: String, error: String },
}

impl core::fmt::Display for FontLoadIssue {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::MissingTfm { font } => write!(f, "font metric file {font}.tfm not found"),
            Self::BadTfm { font, error } => write!(f, "bad metric (TFM) file {font}.tfm: {error}"),
            Self::BadVf { font, error } => write!(f, "bad virtual font file {font}.vf: {error}"),
        }
    }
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
    /// `op` is the instruction's whole op byte (tex.web §545): 0 `=:`, 1 `=:|`, 2 `|=:`,
    /// 3 `|=:|`, 5 `=:|>`, 6 `|=:>`, 7 `|=:|>`, 11 `|=:|>>`.
    Ligature { result_char: u8, keep_left: bool, keep_right: bool, op: u8 },
    Kern(i32), // fix_word (`design_size * 2^-20`)
}

/// A ligature/kern instruction found by [`TfmFont::lig_kern_step`] (tex.web §1039–§1040).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LigKernStep {
    /// Ligature with the instruction's op byte and the ligature character.
    Ligature { op: u8, result_char: u8 },
    Kern(Scaled),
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
    /// Per-left-character `(start, len)` slice into `lig_kern_entries` (sorted by `right`).
    lig_kern_ranges: Box<[(u32, u16); 256]>,
    lig_kern_entries: Vec<(u8, LigKernAction)>,
    /// The left boundary's lig/kern program (`bchar_label`, tex.web §573), sorted by next character.
    boundary_lig_kern: Vec<(u8, LigKernAction)>,
    has_bchar_label: bool,
    /// `font_bchar` and `font_false_bchar` (tex.web §576); 256 is `non_char`.
    bchar: u16,
    false_bchar: u16,
    params: Vec<i32>,
    /// Extensible recipes `[top, mid, bot, rep]`, indexed by the `remainder` of characters
    /// with tag 3.
    exten: Vec<[u8; 4]>,
}

/// `char_info` tags (TeX: The Program §544).
const TAG_LIG: u8 = 1;
const TAG_LIST: u8 = 2;
const TAG_EXT: u8 = 3;

impl TfmFont {
    /// Parse a binary `.tfm` file, applying every consistency check of TeX's
    /// `read_font_info` (TeX: The Program §560–575): header sizes, `char_info` indices,
    /// `fix_word` ranges, ligature/kern program targets, extensible recipes and next-larger
    /// cycles. A file TeX would reject as "Bad metric (TFM) file" yields `Err`.
    pub fn parse(name: impl Into<String>, bytes: &[u8]) -> Result<Self, TfmError> {
        if bytes.len() < 24 {
            return Err(TfmError::TooShort);
        }
        let mut sizes = [0usize; 12];
        for (i, s) in sizes.iter_mut().enumerate() {
            let hw = u16::from_be_bytes([bytes[2 * i], bytes[2 * i + 1]]);
            // TeX §565: every size is a non-negative 15-bit halfword.
            if hw >= 0x8000 {
                return Err(TfmError::InvalidHeader("size field of 32768 or more"));
            }
            *s = hw as usize;
        }
        let [lf, lh, mut bc, mut ec, nw, nh, nd, ni, nl, nk, ne, np] = sizes;

        if bc > ec + 1 || ec > 255 {
            return Err(TfmError::InvalidHeader("invalid bc/ec bounds"));
        }
        if bc > 255 {
            // TeX §566: bc = 256, ec = 255 describes a font without characters.
            bc = 1;
            ec = 0;
        }
        if lh < 2 {
            return Err(TfmError::InvalidHeader("header shorter than two words"));
        }
        if nw == 0 || nh == 0 || nd == 0 || ni == 0 {
            return Err(TfmError::InvalidHeader(
                "empty width/height/depth/italic table",
            ));
        }
        let char_count = ec + 1 - bc;
        let expected_lf = 6 + lh + char_count + nw + nh + nd + ni + nl + nk + ne + np;
        if lf != expected_lf || bytes.len() / 4 < lf {
            return Err(TfmError::LengthMismatch {
                expected_words: expected_lf,
                actual_words: bytes.len() / 4,
            });
        }
        // All word reads below stay inside the first `lf` words, which exist.
        let word = |idx: usize| -> [u8; 4] {
            let o = idx * 4;
            [bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]
        };
        let fix_words = |start: usize, count: usize, table: &'static str| {
            (0..count)
                .map(|i| {
                    let w = word(start + i);
                    // TeX §571 `store_scaled`: the first byte must be 0 or 255.
                    if w[0] == 0 || w[0] == 255 {
                        Ok(i32::from_be_bytes(w))
                    } else {
                        Err(TfmError::BadFixWord { table, index: i })
                    }
                })
                .collect::<Result<Vec<i32>, TfmError>>()
        };

        let mut cursor = 6;
        let checksum = u32::from_be_bytes(word(cursor));
        let design_size_fix = i32::from_be_bytes(word(cursor + 1));
        // TeX §568: the design size is at least 1pt and less than 2048pt.
        if design_size_fix < (1 << 20) {
            return Err(TfmError::InvalidHeader("design size below 1pt"));
        }
        cursor += lh;

        let mut char_info = Vec::with_capacity(char_count);
        for i in 0..char_count {
            let [b0, b1, b2, b3] = word(cursor + i);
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
        let exists = |c: usize| -> bool {
            c >= bc && c <= ec && char_info[c - bc].width_idx != 0
        };

        // TeX §570: indices in range, tag targets valid, next-larger chains acyclic.
        for (i, ci) in char_info.iter().enumerate() {
            let code = (bc + i) as u8;
            let bad = |reason| TfmError::BadCharInfo {
                char_code: code,
                reason,
            };
            if ci.width_idx as usize >= nw
                || ci.height_idx as usize >= nh
                || ci.depth_idx as usize >= nd
                || ci.italic_idx as usize >= ni
            {
                return Err(bad("dimension index out of range"));
            }
            let d = ci.remainder as usize;
            match ci.tag {
                TAG_LIG if d >= nl => return Err(bad("ligature program index out of range")),
                TAG_EXT if d >= ne => return Err(bad("extensible recipe index out of range")),
                TAG_LIST => {
                    if d < bc || d > ec {
                        return Err(bad("next-larger character out of range"));
                    }
                    // Follow the chain while it moves to smaller codes; meeting this
                    // character again means a cycle (chains through larger codes are
                    // checked when those characters are visited).
                    let mut next = d;
                    while next < bc + i {
                        let nci = &char_info[next - bc];
                        if nci.tag != TAG_LIST {
                            break;
                        }
                        next = nci.remainder as usize;
                    }
                    if next == bc + i {
                        return Err(TfmError::CharListCycle { char_code: code });
                    }
                }
                _ => {}
            }
        }

        let widths = fix_words(cursor, nw, "width")?;
        cursor += nw;
        let heights = fix_words(cursor, nh, "height")?;
        cursor += nh;
        let depths = fix_words(cursor, nd, "depth")?;
        cursor += nd;
        let italics = fix_words(cursor, ni, "italic")?;
        cursor += ni;
        if widths[0] != 0 || heights[0] != 0 || depths[0] != 0 || italics[0] != 0 {
            return Err(TfmError::InvalidHeader(
                "first width/height/depth/italic is not zero",
            ));
        }

        // TeX §573: ligature/kern program.
        let lig_kern_raw: Vec<u32> = (0..nl)
            .map(|i| u32::from_be_bytes(word(cursor + i)))
            .collect();
        let mut bchar = 256usize;
        for (k, &instr) in lig_kern_raw.iter().enumerate() {
            let [a, b, c, d] = instr.to_be_bytes().map(|x| x as usize);
            let bad = |reason| TfmError::BadLigKern { index: k, reason };
            if a > 128 {
                if 256 * c + d >= nl {
                    return Err(bad("indirect program start out of range"));
                }
                if a == 255 && k == 0 {
                    bchar = b;
                }
            } else {
                if b != bchar && !exists(b) {
                    return Err(bad("next character does not exist"));
                }
                if c < 128 {
                    if !exists(d) {
                        return Err(bad("ligature character does not exist"));
                    }
                } else if 256 * (c - 128) + d >= nk {
                    return Err(bad("kern index out of range"));
                }
                if a < 128 && k + a + 1 >= nl {
                    return Err(bad("skip runs past the end of the program"));
                }
            }
        }
        cursor += nl;
        let kerns = fix_words(cursor, nk, "kern")?;
        cursor += nk;

        // TeX §574: extensible recipes.
        let mut exten = Vec::with_capacity(ne);
        for k in 0..ne {
            let piece = word(cursor + k);
            let [top, mid, bot, rep] = piece.map(|x| x as usize);
            let ok = (top == 0 || exists(top))
                && (mid == 0 || exists(mid))
                && (bot == 0 || exists(bot))
                && exists(rep);
            if !ok {
                return Err(TfmError::BadExtensible { index: k });
            }
            exten.push(piece);
        }
        cursor += ne;

        // TeX §575: parameters; all but the slant are fix_words.
        let mut params = Vec::with_capacity(np);
        for k in 0..np {
            let w = word(cursor + k);
            if k > 0 && w[0] != 0 && w[0] != 255 {
                return Err(TfmError::BadFixWord {
                    table: "param",
                    index: k,
                });
            }
            params.push(i32::from_be_bytes(w));
        }

        // Pre-compile ligature/kerning programs into O(1) lookup pairs: the first instruction
        // for each next character before the program stops wins, as in tex.web §1039.
        let compile_program = |mut step_idx: usize| -> Vec<(u8, LigKernAction)> {
            let mut out = Vec::new();
            let mut insert = |next: u8, act: LigKernAction| out.push((next, act));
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
                            insert(next_char, LigKernAction::Kern(k));
                        }
                    } else {
                        let b = op_byte & 0x03;
                        insert(
                            next_char,
                            LigKernAction::Ligature {
                                result_char: rem_byte,
                                keep_left: (b & 0x02) != 0,
                                keep_right: (b & 0x01) != 0,
                                op: op_byte,
                            },
                        );
                    }
                }
                if skip_byte >= 128 {
                    break;
                }
                step_idx += 1 + (skip_byte as usize);
            }
            out
        };
        let mut lig_kern_ranges = Box::new([(0u32, 0u16); 256]);
        let mut lig_kern_entries: Vec<(u8, LigKernAction)> = Vec::new();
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
            let start = lig_kern_entries.len() as u32;
            let mut seen = [false; 256];
            for (next, act) in compile_program(step_idx) {
                if !seen[next as usize] {
                    seen[next as usize] = true;
                    lig_kern_entries.push((next, act));
                }
            }
            let slice = &mut lig_kern_entries[start as usize..];
            slice.sort_unstable_by_key(|&(n, _)| n);
            lig_kern_ranges[left_ch as usize] = (start, slice.len() as u16);
        }
        // TeX §573: a final instruction with skip byte 255 gives the left boundary's program
        // (`bchar_label`); §576: `font_bchar`, and `font_false_bchar` unless that character
        // exists.
        let mut boundary_lig_kern: Vec<(u8, LigKernAction)> = Vec::new();
        let mut has_bchar_label = false;
        if let Some(&last) = lig_kern_raw.last() {
            if (last >> 24) & 0xff == 255 {
                let label = 256 * ((last >> 8) & 0xff) as usize + (last & 0xff) as usize;
                if label < lig_kern_raw.len() {
                    has_bchar_label = true;
                    let mut seen = [false; 256];
                    for (next, act) in compile_program(label) {
                        if !seen[next as usize] {
                            seen[next as usize] = true;
                            boundary_lig_kern.push((next, act));
                        }
                    }
                    boundary_lig_kern.sort_unstable_by_key(|&(n, _)| n);
                }
            }
        }
        let bchar_u16 = bchar.min(256) as u16;
        let false_bchar = if bchar < 256 && exists(bchar) { 256 } else { bchar_u16 };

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
            lig_kern_ranges,
            lig_kern_entries,
            boundary_lig_kern,
            has_bchar_label,
            bchar: bchar_u16,
            false_bchar,
            params,
            exten,
        })
    }

    #[inline]
    fn info(&self, code: u8) -> Option<&RawCharInfo> {
        if code < self.bc || code > self.ec {
            return None;
        }
        self.char_info.get((code - self.bc) as usize)
    }

    /// Whether the font has a glyph for `code` (TeX's `char_exists`: in `bc..=ec` with a
    /// non-zero width index).
    #[inline]
    pub fn char_exists(&self, code: u8) -> bool {
        self.info(code).is_some_and(|ci| ci.width_idx != 0)
    }

    /// Metrics of `code`, or `None` if the font has no such character. Unlike
    /// [`TfmFont::glyph_metrics`] this never invents a substitute width.
    pub fn glyph_metrics_checked(&self, code: u8, at_size: Scaled) -> Option<GlyphMetrics> {
        self.char_exists(code)
            .then(|| self.glyph_metrics(code, at_size))
    }

    /// Next larger variant of `code` (TFM `list_tag` / "charlist"), used for growing math
    /// delimiters and radicals. The link is in `bc..=ec` and chains are acyclic; check
    /// [`TfmFont::char_exists`] on the result, as TeX does.
    pub fn next_larger(&self, code: u8) -> Option<u8> {
        let ci = self.info(code)?;
        (ci.tag == TAG_LIST).then_some(ci.remainder)
    }

    /// Extensible recipe of `code` (TFM `ext_tag` / "varchar"): pieces for building a
    /// delimiter of arbitrary size. Every named piece exists in the font.
    pub fn extensible_recipe(&self, code: u8) -> Option<ExtensibleRecipe> {
        let ci = self.info(code)?;
        if ci.tag != TAG_EXT {
            return None;
        }
        let [top, mid, bot, rep] = *self.exten.get(ci.remainder as usize)?;
        let piece = |c: u8| (c != 0).then_some(c);
        Some(ExtensibleRecipe {
            top: piece(top),
            mid: piece(mid),
            bot: piece(bot),
            rep,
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
            lig_kern_ranges: Box::new([(0u32, 0u16); 256]),
            lig_kern_entries: Vec::new(),
            boundary_lig_kern: Vec::new(),
            has_bchar_label: false,
            bchar: 256,
            false_bchar: 256,
            params,
            exten: Vec::new(),
        }
    }

    #[inline]
    /// Metrics of `code`. Codes outside `bc..=ec` get a made-up half-em box (use
    /// [`TfmFont::glyph_metrics_checked`] to tell missing characters apart).
    pub fn glyph_metrics(&self, code: u8, at_size: Scaled) -> GlyphMetrics {
        let Some(&ci) = self.info(code) else {
            return GlyphMetrics {
                width: Scaled::from_tfm_fix_word(1 << 19, at_size),
                height: Scaled::from_tfm_fix_word((0.68 * (1 << 20) as f64) as i32, at_size),
                depth: Scaled::ZERO,
                italic: Scaled::ZERO,
            };
        };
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
    fn lookup_lig_kern_slice(slice: &[(u8, LigKernAction)], right: u8) -> Option<&LigKernAction> {
        if slice.len() <= 16 {
            for (r, act) in slice {
                if *r == right {
                    return Some(act);
                }
            }
            None
        } else {
            slice
                .binary_search_by_key(&right, |&(r, _)| r)
                .ok()
                .map(|i| &slice[i].1)
        }
    }

    #[inline]
    fn lookup_pair(&self, left: u8, right: u8) -> Option<&LigKernAction> {
        let (start, len) = self.lig_kern_ranges[left as usize];
        if len == 0 {
            return None;
        }
        let s = start as usize;
        Self::lookup_lig_kern_slice(&self.lig_kern_entries[s..s + len as usize], right)
    }

    /// The instruction TeX's main loop finds for the pair (`left`, `right`) (tex.web §1039):
    /// the first one for `right` in `left`'s lig/kern program, or in the left boundary's
    /// program (`bchar_label`) when `left` is `None`. `right` is 256 (`non_char`) for no
    /// character, which never matches.
    #[inline]
    pub fn lig_kern_step(&self, left: Option<u8>, right: u16, at_size: Scaled) -> Option<LigKernStep> {
        let right = u8::try_from(right).ok()?;
        let act = match left {
            Some(l) => self.lookup_pair(l, right)?,
            None => Self::lookup_lig_kern_slice(&self.boundary_lig_kern, right)?,
        };
        Some(match *act {
            LigKernAction::Ligature { result_char, op, .. } => LigKernStep::Ligature { op, result_char },
            LigKernAction::Kern(fix) => LigKernStep::Kern(Scaled::from_tfm_fix_word(fix, at_size)),
        })
    }

    /// The font's boundary character (`font_bchar`, tex.web §576), or 256 (`non_char`).
    #[inline]
    pub fn boundary_char(&self) -> u16 {
        self.bchar
    }

    /// `font_false_bchar` (tex.web §576): the boundary character unless it exists in the
    /// font, else 256.
    #[inline]
    pub fn false_boundary_char(&self) -> u16 {
        self.false_bchar
    }

    /// Whether the font has a lig/kern program for the left boundary (`bchar_label`).
    #[inline]
    pub fn has_left_boundary_program(&self) -> bool {
        self.has_bchar_label
    }

    /// Whether character `code` has a lig/kern program (`char_tag = lig_tag`, tex.web §545).
    #[inline]
    pub fn has_lig_kern_program(&self, code: u8) -> bool {
        self.info(code).is_some_and(|ci| ci.tag == TAG_LIG && ci.width_idx != 0)
    }

    #[inline]
    pub fn lig_kern(&self, left: u8, right: u8, at_size: Scaled) -> Option<ResolvedLigKern> {
        match self.lookup_pair(left, right)? {
            LigKernAction::Ligature {
                result_char,
                keep_left,
                keep_right,
                ..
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

    /// Number of `\fontdimen` parameters TeX gives the font: at least 7 (tex.web §575).
    pub fn param_count(&self) -> usize {
        self.params.len().max(7)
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
    /// Missing or rejected font files, in load order. See [`FontSystem::load_issues`].
    issues: Vec<FontLoadIssue>,
    /// Per standard style: LaTeX's size table (size in sp, slot of the design-size font).
    /// Empty for a style whose base slot is not the Computer Modern font (e.g. Times).
    design_sizes: [Vec<(i32, u16)>; 8],
    /// Slots of the extra math fonts (see [`MATH_EXTRA_FONTS`]), by TFM name; fonts missing
    /// from the file system are absent.
    math_extras: Vec<(&'static str, u16)>,
    /// LaTeX's math alphabets in Computer Modern whatever the text fonts are (fontmath.ltx's
    /// `operators` is OT1/cmr, `\mathbf` OT1/cmr/bx, `\mathit` OT1/cmr/m/it): size table of
    /// slots for cmr, cmbx and cmti, never the (possibly Times) base slots.
    math_text: [Vec<(i32, u16)>; 3],
}

/// Math fonts beyond the eight standard styles that LaTeX's font definition files select for
/// math families (amsfonts' cmex sizes, `AMSa`/`AMSb`, `\mathsf`, `\mathfrak`, the bold math
/// version, `\mathscr`), with the style recorded for each.
const MATH_EXTRA_FONTS: &[(&str, FontStyle)] = &[
    ("cmex7", FontStyle::MathExtension),
    ("cmex8", FontStyle::MathExtension),
    ("cmex9", FontStyle::MathExtension),
    ("msam5", FontStyle::MathSymbol),
    ("msam7", FontStyle::MathSymbol),
    ("msam10", FontStyle::MathSymbol),
    ("msbm5", FontStyle::MathSymbol),
    ("msbm7", FontStyle::MathSymbol),
    ("msbm10", FontStyle::MathSymbol),
    ("cmss8", FontStyle::Roman),
    ("cmss9", FontStyle::Roman),
    ("cmss10", FontStyle::Roman),
    ("cmss12", FontStyle::Roman),
    ("cmss17", FontStyle::Roman),
    ("eufm5", FontStyle::MathSymbol),
    ("eufm7", FontStyle::MathSymbol),
    ("eufm10", FontStyle::MathSymbol),
    ("cmmib5", FontStyle::MathItalic),
    ("cmmib6", FontStyle::MathItalic),
    ("cmmib7", FontStyle::MathItalic),
    ("cmmib8", FontStyle::MathItalic),
    ("cmmib9", FontStyle::MathItalic),
    ("cmmib10", FontStyle::MathItalic),
    ("cmbsy5", FontStyle::MathSymbol),
    ("cmbsy6", FontStyle::MathSymbol),
    ("cmbsy7", FontStyle::MathSymbol),
    ("cmbsy8", FontStyle::MathSymbol),
    ("cmbsy9", FontStyle::MathSymbol),
    ("cmbsy10", FontStyle::MathSymbol),
    ("rsfs5", FontStyle::MathSymbol),
    ("rsfs7", FontStyle::MathSymbol),
    ("rsfs10", FontStyle::MathSymbol),
];

/// Which font LaTeX loads for math family `fam` at `size_pt` (the `.fd` tables of omxcmex.fd /
/// amsfonts.sty, umsa.fd, umsb.fd, ot1cmss.fd, ueuf.fd, omlcmm.fd, omscmsy.fd, ursfs.fd).
/// `None` for families served by the standard styles.
fn math_extra_font(fam: u8, size_pt: f64, ams_cmex: bool) -> Option<&'static str> {
    // `<-6>x5 <6-8>x7 <8->x10` (the amsfonts .fd files).
    let ams_three = |five: &'static str, seven: &'static str, ten: &'static str| {
        Some(if size_pt < 6.0 {
            five
        } else if size_pt < 8.0 {
            seven
        } else {
            ten
        })
    };
    // `<5><6><7><8><9>gen*name <10>...name10`: the design size equal to the requested size,
    // the nearest one for sizes not listed.
    let gen = |names: &[&'static str; 6]| {
        let i = (size_pt.round() as i64).clamp(5, 10) as usize - 5;
        Some(names[i])
    };
    match fam {
        3 => {
            if !ams_cmex {
                return Some("cmex10");
            }
            Some(if size_pt < 7.5 {
                "cmex7"
            } else if size_pt < 8.5 {
                "cmex8"
            } else if size_pt < 9.5 {
                "cmex9"
            } else {
                "cmex10"
            })
        }
        4 => ams_three("msam5", "msam7", "msam10"),
        5 => ams_three("msbm5", "msbm7", "msbm10"),
        8 => Some(if size_pt < 8.5 {
            "cmss8"
        } else if size_pt < 9.5 {
            "cmss9"
        } else if size_pt < 11.5 {
            "cmss10"
        } else if size_pt < 16.0 {
            "cmss12"
        } else {
            "cmss17"
        }),
        10 => ams_three("eufm5", "eufm7", "eufm10"),
        11 => gen(&["cmmib5", "cmmib6", "cmmib7", "cmmib8", "cmmib9", "cmmib10"]),
        12 => gen(&["cmbsy5", "cmbsy6", "cmbsy7", "cmbsy8", "cmbsy9", "cmbsy10"]),
        13 => Some(if size_pt < 6.5 {
            "rsfs5"
        } else if size_pt < 7.5 {
            "rsfs7"
        } else {
            "rsfs10"
        }),
        _ => None,
    }
}

/// LaTeX's font-size tables for the standard Computer Modern shapes, in hundredths of a pt
/// (ot1cmr.fd, omlcmm.fd, omscmsy.fd and ot1cmtt.fd in TeX Live): which design size LaTeX
/// loads for each size it offers. `None`: one font scaled to every size.
fn design_size_table(style: FontStyle) -> Option<&'static [(u32, &'static str)]> {
    const ROMAN: &[(u32, &str)] = &[
        (500, "cmr5"), (600, "cmr6"), (700, "cmr7"), (800, "cmr8"), (900, "cmr9"),
        (1000, "cmr10"), (1095, "cmr10"), (1200, "cmr12"), (1440, "cmr12"),
        (1728, "cmr17"), (2074, "cmr17"), (2488, "cmr17"),
    ];
    const BOLD: &[(u32, &str)] = &[
        (500, "cmbx5"), (600, "cmbx6"), (700, "cmbx7"), (800, "cmbx8"), (900, "cmbx9"),
        (1000, "cmbx10"), (1095, "cmbx10"), (1200, "cmbx12"), (1440, "cmbx12"),
        (1728, "cmbx12"), (2074, "cmbx12"), (2488, "cmbx12"),
    ];
    const ITALIC: &[(u32, &str)] = &[
        (500, "cmti7"), (600, "cmti7"), (700, "cmti7"), (800, "cmti8"), (900, "cmti9"),
        (1000, "cmti10"), (1095, "cmti10"), (1200, "cmti12"), (1440, "cmti12"),
        (1728, "cmti12"), (2074, "cmti12"), (2488, "cmti12"),
    ];
    const TYPEWRITER: &[(u32, &str)] = &[
        (500, "cmtt8"), (600, "cmtt8"), (700, "cmtt8"), (800, "cmtt8"), (900, "cmtt9"),
        (1000, "cmtt10"), (1095, "cmtt10"), (1200, "cmtt12"), (1440, "cmtt12"),
        (1728, "cmtt12"), (2074, "cmtt12"), (2488, "cmtt12"),
    ];
    const MATH_ITALIC: &[(u32, &str)] = &[
        (500, "cmmi5"), (600, "cmmi6"), (700, "cmmi7"), (800, "cmmi8"), (900, "cmmi9"),
        (1000, "cmmi10"), (1095, "cmmi10"), (1200, "cmmi12"), (1440, "cmmi12"),
        (1728, "cmmi12"), (2074, "cmmi12"), (2488, "cmmi12"),
    ];
    const MATH_SYMBOL: &[(u32, &str)] = &[
        (500, "cmsy5"), (600, "cmsy6"), (700, "cmsy7"), (800, "cmsy8"), (900, "cmsy9"),
        (1000, "cmsy10"), (1095, "cmsy10"), (1200, "cmsy10"), (1440, "cmsy10"),
        (1728, "cmsy10"), (2074, "cmsy10"), (2488, "cmsy10"),
    ];
    match style {
        FontStyle::Roman => Some(ROMAN),
        FontStyle::Bold => Some(BOLD),
        FontStyle::Italic => Some(ITALIC),
        FontStyle::Typewriter => Some(TYPEWRITER),
        FontStyle::MathItalic => Some(MATH_ITALIC),
        FontStyle::MathSymbol => Some(MATH_SYMBOL),
        // cmbxti10 and cmex10 come in one size (`<->cmbxti10`, `sfixed*cmex10`).
        FontStyle::BoldItalic | FontStyle::MathExtension => None,
    }
}

/// The TFM LaTeX's size tables give a standard style at `size` (cmr17 for 17.28pt Roman,
/// cmbx12 for 14.4pt bold, ...), as `FontSystem::resolve` uses it; `None` for one-size fonts.
pub fn latex_design_tfm(style: FontStyle, size: Scaled) -> Option<&'static str> {
    let table = design_size_table(style)?;
    let s = size.sp() as i64;
    table
        .iter()
        .min_by_key(|&&(h, _)| ((h as i64 * 65_536 / 100) - s).abs())
        .map(|&(_, name)| name)
}

const STANDARD_STYLES: [FontStyle; 8] = [
    FontStyle::Roman,
    FontStyle::Bold,
    FontStyle::Italic,
    FontStyle::BoldItalic,
    FontStyle::Typewriter,
    FontStyle::MathItalic,
    FontStyle::MathSymbol,
    FontStyle::MathExtension,
];

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

type TfmCacheMap = HashMap<(String, usize, u64), Arc<TfmFont>>;
static PARSED_TFM_CACHE: OnceLock<RwLock<TfmCacheMap>> = OnceLock::new();

/// Read and parse `name.tfm`; a missing (if `report_missing`) or rejected file is recorded.
fn load_tfm_file(
    issues: &mut Vec<FontLoadIssue>,
    vfs: &dyn VirtualFileSystem,
    name: &str,
    report_missing: bool,
) -> Option<Arc<TfmFont>> {
    let Some(bytes) = vfs.read_tfm(name) else {
        if report_missing {
            issues.push(FontLoadIssue::MissingTfm {
                font: name.to_string(),
            });
        }
        return None;
    };
    let key = (name.to_string(), bytes.len(), fnv1a_64(&bytes));
    let cache = PARSED_TFM_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    if let Some(hit) = cache.read().unwrap().get(&key).cloned() {
        return Some(hit);
    }
    match TfmFont::parse(name, &bytes) {
        Ok(tfm) => {
            let arc = Arc::new(tfm);
            let mut w = cache.write().unwrap();
            if w.len() >= 512 {
                w.clear();
            }
            w.insert(key, Arc::clone(&arc));
            Some(arc)
        }
        Err(error) => {
            issues.push(FontLoadIssue::BadTfm {
                font: name.to_string(),
                error,
            });
            None
        }
    }
}

/// Read and parse `name.vf` if it exists; a rejected file is recorded.
fn load_vf_file(
    issues: &mut Vec<FontLoadIssue>,
    vfs: &dyn VirtualFileSystem,
    name: &str,
) -> Option<VirtualFont> {
    let bytes = vfs.read_vf(name)?;
    match VirtualFont::parse(name, &bytes) {
        Ok(vf) => Some(vf),
        Err(error) => {
            issues.push(FontLoadIssue::BadVf {
                font: name.to_string(),
                error,
            });
            None
        }
    }
}

impl FontSystem {
    /// Font files that were missing or rejected so far (fallback metrics were substituted).
    /// The font system never fails a load itself; the caller decides whether to report these.
    pub fn load_issues(&self) -> &[FontLoadIssue] {
        &self.issues
    }

    /// Drain the recorded [`FontLoadIssue`]s.
    pub fn take_load_issues(&mut self) -> Vec<FontLoadIssue> {
        std::mem::take(&mut self.issues)
    }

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
        let mut issues = Vec::new();

        let fonts = mapping.map(|(style, tfm_name)| {
            let arc = if let Some(parsed) = load_tfm_file(&mut issues, vfs, tfm_name, true) {
                loaded_real_tfms += 1;
                parsed
            } else {
                Arc::new(TfmFont::builtin_fallback(style))
            };
            let ds = arc.design_size();
            slots.push(FontSlotDescriptor {
                tfm_name: tfm_name.to_string(),
                style,
                at_size: ds,
                skewchar: -1,
                hyphenchar: 45,
                params: Vec::new(),
                id_text: String::new(),
            });
            dynamic_tfms.push(Arc::clone(&arc));
            arc
        });

        let mut fs = Self {
            fonts,
            dynamic_tfms,
            virtual_fonts: HashMap::new(),
            slots,
            loaded_real_tfms,
            loaded_virtual_fonts: 0,
            issues,
            design_sizes: Default::default(),
            math_extras: Vec::new(),
            math_text: Default::default(),
        };
        fs.load_design_sizes(vfs);
        fs
    }

    /// Load the design-size fonts LaTeX uses for the standard styles (cmr7 for 7pt, cmr12 for
    /// 12pt, ...) as extra slots, reusing a slot that already holds the font. Fonts missing
    /// from `vfs` are skipped: that size then scales the style's base font, as before.
    fn load_design_sizes(&mut self, vfs: &dyn VirtualFileSystem) {
        for style in STANDARD_STYLES {
            let idx = style as usize;
            let mut table = Vec::new();
            if let Some(sizes) = design_size_table(style) {
                // Only for the Computer Modern base font (not e.g. the Times virtual fonts).
                let base_cm = sizes.iter().any(|&(_, n)| n == self.slots[idx].tfm_name)
                    && self.slots[idx].tfm_name.ends_with("10");
                if base_cm {
                    for &(hundredths, name) in sizes {
                        let size_sp = (hundredths as i64 * 65_536 / 100) as i32;
                        if let Some(slot) = self.design_size_slot(style, name, vfs) {
                            table.push((size_sp, slot));
                        }
                    }
                }
            }
            self.design_sizes[idx] = table;
        }
        self.load_math_extras(vfs);
    }

    /// Load [`MATH_EXTRA_FONTS`] into slots, in a fixed order (so slot numbers do not depend
    /// on the document), unless the base math fonts are not Computer Modern.
    fn load_math_extras(&mut self, vfs: &dyn VirtualFileSystem) {
        self.math_extras.clear();
        if self.slots[FontStyle::MathExtension as usize].tfm_name != "cmex10" {
            return;
        }
        for &(name, style) in MATH_EXTRA_FONTS {
            if let Some(slot) = self.design_size_slot(style, name, vfs) {
                self.math_extras.push((name, slot));
            }
        }
        for (i, style) in [FontStyle::Roman, FontStyle::Bold, FontStyle::Italic]
            .into_iter()
            .enumerate()
        {
            let mut table = Vec::new();
            for &(hundredths, name) in design_size_table(style).unwrap_or(&[]) {
                let size_sp = (hundredths as i64 * 65_536 / 100) as i32;
                // A slot of its own for the 10pt fonts, which are the base slots that Times
                // replaces.
                let existing = self
                    .slots
                    .iter()
                    .enumerate()
                    .skip(STANDARD_STYLES.len())
                    .find(|(_, d)| d.tfm_name == name && d.style == style)
                    .map(|(i, _)| i as u16);
                let slot = match existing {
                    Some(s) => Some(s),
                    None => load_tfm_file(&mut self.issues, vfs, name, false).map(|tfm| {
                        self.loaded_real_tfms += 1;
                        let id = self.slots.len() as u16;
                        self.slots.push(FontSlotDescriptor {
                            tfm_name: name.to_string(),
                            style,
                            at_size: tfm.design_size(),
                            skewchar: -1,
                            hyphenchar: 45,
                            params: Vec::new(),
                            id_text: String::new(),
                        });
                        self.dynamic_tfms.push(tfm);
                        id
                    }),
                };
                if let Some(slot) = slot {
                    table.push((size_sp, slot));
                }
            }
            self.math_text[i] = table;
        }
    }

    /// The font of math family `fam` at `size` as the built-in LaTeX layer sets the families
    /// up (see `ferritex_vm::math_ast::fam`): 0 cmr, 1 cmmi, 2 cmsy, 3 cmex (`sfixed*cmex10`, or
    /// cmex7–cmex10 when amsfonts is loaded: `ams_cmex`), 4 msam, 5 msbm, 6 cmbx, 7 cmti,
    /// 8 cmss, 9 cmtt, 10 eufm, 11 cmmib, 12 cmbsy, 13 rsfs. Design sizes follow LaTeX's
    /// font definition files. `None` for other families or fonts that are not available.
    pub fn math_family_key(&self, fam: u8, size: Scaled, ams_cmex: bool) -> Option<FontKey> {
        let styled = |style: FontStyle| Some(FontKey::styled(style, size));
        let cm_text = |i: usize, style: FontStyle| {
            let table = &self.math_text[i];
            if table.is_empty() {
                return Some(FontKey::styled(style, size));
            }
            let s = size.sp();
            let mut best = table[0];
            for &e in &table[1..] {
                if (e.0 - s).abs() < (best.0 - s).abs() {
                    best = e;
                }
            }
            Some(FontKey {
                style,
                size_sp: size,
                tfm_id: best.1,
                expand_permille: 0,
            })
        };
        match fam {
            0 => cm_text(0, FontStyle::Roman),
            1 => styled(FontStyle::MathItalic),
            2 => styled(FontStyle::MathSymbol),
            6 => cm_text(1, FontStyle::Bold),
            7 => cm_text(2, FontStyle::Italic),
            9 => styled(FontStyle::Typewriter),
            _ => {
                let name = math_extra_font(fam, size.to_pt_f64(), ams_cmex)?;
                if fam == 3 && !ams_cmex {
                    // `sfixed*cmex10`: cmex10 at its design size whatever the size asked for.
                    return Some(FontKey::styled(FontStyle::MathExtension, Scaled::from_pt_int(10)));
                }
                if name == "cmex10" {
                    return Some(FontKey::styled(FontStyle::MathExtension, size));
                }
                let &(_, slot) = self.math_extras.iter().find(|(n, _)| *n == name)?;
                let style = self.slots.get(slot as usize)?.style;
                Some(FontKey {
                    style,
                    size_sp: size,
                    tfm_id: slot,
                    expand_permille: 0,
                })
            }
        }
    }

    fn design_size_slot(&mut self, style: FontStyle, name: &str, vfs: &dyn VirtualFileSystem) -> Option<u16> {
        if self.slots[style as usize].tfm_name == name {
            return Some(style as u16);
        }
        if let Some(i) = self.slots.iter().position(|d| d.tfm_name == name && d.style == style) {
            return Some(i as u16);
        }
        let tfm = load_tfm_file(&mut self.issues, vfs, name, false)?;
        self.loaded_real_tfms += 1;
        let id = self.slots.len() as u16;
        self.slots.push(FontSlotDescriptor {
            tfm_name: name.to_string(),
            style,
            at_size: tfm.design_size(),
            skewchar: -1,
            hyphenchar: 45,
            params: Vec::new(),
            id_text: String::new(),
        });
        self.dynamic_tfms.push(tfm);
        Some(id)
    }

    /// The key LaTeX would actually typeset with: a standard-style key (`FontKey::styled`)
    /// at a size LaTeX's tables give a design size for uses that font (7pt Roman is cmr7,
    /// not cmr10 scaled). The size is kept; the nearest listed size picks the font.
    #[inline]
    pub fn resolve(&self, key: FontKey) -> FontKey {
        if key.tfm_id & 0x8000 != 0 {
            return FontKey {
                tfm_id: key.tfm_id & 0x7fff,
                ..key
            };
        }
        let idx = key.style as usize;
        if key.tfm_id as usize != idx || idx >= 8 {
            return key;
        }
        let table = &self.design_sizes[idx];
        if table.is_empty() {
            return key;
        }
        let s = key.size_sp.sp();
        let mut best = table[0];
        for &e in &table[1..] {
            if (e.0 - s).abs() < (best.0 - s).abs() {
                best = e;
            }
        }
        FontKey { tfm_id: best.1, ..key }
    }

    pub fn restore_slots(&mut self, saved_slots: Vec<FontSlotDescriptor>, vfs: &dyn VirtualFileSystem) {
        self.slots.clear();
        self.dynamic_tfms.clear();
        self.virtual_fonts.clear();
        self.loaded_virtual_fonts = 0;
        for (idx, desc) in saved_slots.into_iter().enumerate() {
            let tfm_arc = match load_tfm_file(&mut self.issues, vfs, &desc.tfm_name, true) {
                Some(parsed) => parsed,
                None => Arc::clone(&self.fonts[desc.style as usize]),
            };
            if let Some(vf) = load_vf_file(&mut self.issues, vfs, &desc.tfm_name) {
                self.virtual_fonts.insert(idx as u16, Arc::new(vf));
                self.loaded_virtual_fonts += 1;
            }
            self.dynamic_tfms.push(tfm_arc);
            self.slots.push(desc);
        }
        self.load_design_sizes(vfs);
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
        let tfm_arc = if let Some(parsed) = load_tfm_file(&mut self.issues, vfs, clean, true) {
            self.loaded_real_tfms += 1;
            parsed
        } else {
            Arc::clone(&self.fonts[style as usize])
        };

        let base_design = tfm_arc.design_size();
        let at_size = if let Some(at) = at_size_opt {
            at
        } else if let Some(scale) = scaled_permille {
            Scaled::xn_over_d(base_design.sp(), scale as i32, 1000)
        } else {
            base_design
        };

        let id = self.slots.len() as u16;
        if let Some(vf) = load_vf_file(&mut self.issues, vfs, clean) {
            self.virtual_fonts.insert(id, Arc::new(vf));
            self.loaded_virtual_fonts += 1;
        }
        self.slots.push(FontSlotDescriptor {
            tfm_name: clean.to_string(),
            style,
            at_size,
            skewchar: -1,
            hyphenchar: 45,
            params: Vec::new(),
            id_text: String::new(),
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

    /// The slot of `tfm_name` at `size`, loading it if it is not loaded yet (TeX shares a
    /// font loaded twice at the same size, tex.web §1260).
    pub fn shared_font(&mut self, tfm_name: &str, size: Scaled, vfs: &dyn VirtualFileSystem) -> FontKey {
        if let Some(i) = self
            .slots
            .iter()
            .position(|d| d.tfm_name == tfm_name && d.at_size == size)
        {
            return self.slot_font_key(i as u16);
        }
        self.declare_font(tfm_name, Some(size), None, vfs).1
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

    pub fn set_hyphenchar(&mut self, slot_id: u16, c: i32) {
        if let Some(desc) = self.slots.get_mut(slot_id as usize) {
            desc.hyphenchar = c;
        }
    }

    pub fn set_id_text(&mut self, slot_id: u16, name: &str) {
        if let Some(desc) = self.slots.get_mut(slot_id as usize) {
            desc.id_text = name.to_string();
        }
    }

    /// The name the font was declared with (`\font\tenrm` gives "tenrm"), if any.
    pub fn id_text(&self, slot_id: u16) -> Option<&str> {
        self.slots.get(slot_id as usize).map(|d| d.id_text.as_str()).filter(|s| !s.is_empty())
    }

    pub fn hyphenchar(&self, slot_id: u16) -> i32 {
        self.slots.get(slot_id as usize).map_or(-1, |d| d.hyphenchar)
    }

    /// tex.web §578 find_font_dimen: the `n`th parameter of font `slot_id` (1-based), growing
    /// the array when the font is the most recently loaded one (§580); `None` is TeX's
    /// "Font x has only k fontdimen parameters" (`Err(k)`).
    fn font_dimen_slot(&mut self, slot_id: u16, n: usize) -> Result<&mut i32, usize> {
        let last = self.slots.len().saturating_sub(1) == slot_id as usize;
        let tfm = self.dynamic_tfms.get(slot_id as usize).cloned();
        let Some(desc) = self.slots.get_mut(slot_id as usize) else {
            return Err(0);
        };
        if desc.params.is_empty() {
            if let Some(tfm) = &tfm {
                let k = tfm.param_count();
                desc.params = (1..=k).map(|i| tfm.font_dimen(i, desc.at_size).sp()).collect();
            }
        }
        if n == 0 {
            return Err(desc.params.len());
        }
        if n > desc.params.len() {
            if !last {
                return Err(desc.params.len());
            }
            desc.params.resize(n, 0);
        }
        Ok(&mut desc.params[n - 1])
    }

    /// `\fontdimen n f` (reading may grow the last font's array, as in TeX).
    pub fn read_font_dimen(&mut self, slot_id: u16, n: usize) -> Result<Scaled, usize> {
        if let Some(desc) = self.slots.get(slot_id as usize) {
            if desc.params.is_empty() || n > desc.params.len() {
                let last = self.slots.len() - 1 == slot_id as usize;
                if !last && n >= 1 {
                    // Untouched font: answer from the TFM without materialising the array.
                    if let Some(tfm) = self.dynamic_tfms.get(slot_id as usize) {
                        if n <= tfm.param_count() && desc.params.is_empty() {
                            return Ok(tfm.font_dimen(n, desc.at_size));
                        }
                    }
                }
            } else if n >= 1 {
                return Ok(Scaled::from_sp(desc.params[n - 1]));
            }
        }
        self.font_dimen_slot(slot_id, n).map(|v| Scaled::from_sp(*v))
    }

    /// `\fontdimen n f = d`.
    pub fn set_font_dimen(&mut self, slot_id: u16, n: usize, d: Scaled) -> Result<(), usize> {
        *self.font_dimen_slot(slot_id, n)? = d.sp();
        Ok(())
    }

    /// The assigned value of parameter `n` of slot `slot_id`, if its array was touched.
    #[inline]
    fn param_override(&self, slot_id: u16, n: usize) -> Option<Scaled> {
        let d = self.slots.get(slot_id as usize)?;
        d.params.get(n.checked_sub(1)?).map(|&v| Scaled::from_sp(v))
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
        self.activate_style_virtual_fonts(
            &[
                (FontStyle::Roman, "ptmr7t"),
                (FontStyle::Bold, "ptmb7t"),
                (FontStyle::Italic, "ptmri7t"),
                (FontStyle::BoldItalic, "ptmbi7t"),
            ],
            vfs,
        );
    }

    /// Switches standard text slots (`Roman`, `Bold`, `Italic`, `BoldItalic`) to Linux Libertine
    /// OT1 Virtual Fonts (`LinLibertine*-tlf-ot1.vf` -> `LinLibertine*.pfb`, as `acmart.cls` does)
    /// when available in `vfs`.
    pub fn activate_libertine_virtual_fonts(&mut self, vfs: &dyn VirtualFileSystem) {
        self.activate_style_virtual_fonts(
            &[
                (FontStyle::Roman, "LinLibertineT-tlf-ot1"),
                (FontStyle::Bold, "LinLibertineTB-tlf-ot1"),
                (FontStyle::Italic, "LinLibertineTI-tlf-ot1"),
                (FontStyle::BoldItalic, "LinLibertineTBI-tlf-ot1"),
            ],
            vfs,
        );
    }

    fn activate_style_virtual_fonts(
        &mut self,
        targets: &[(FontStyle, &str)],
        vfs: &dyn VirtualFileSystem,
    ) {
        for &(style, vf_name) in targets {
            let idx = style as usize;
            // Optional class/package virtual fonts: only a present-but-bad file is an issue.
            if let Some(arc) = load_tfm_file(&mut self.issues, vfs, vf_name, false) {
                self.design_sizes[idx].clear();
                self.fonts[idx] = Arc::clone(&arc);
                if idx < self.dynamic_tfms.len() {
                    self.dynamic_tfms[idx] = Arc::clone(&arc);
                }
                if idx < self.slots.len() {
                    self.slots[idx].tfm_name = vf_name.to_string();
                }
                if let Some(vf) = load_vf_file(&mut self.issues, vfs, vf_name) {
                    self.virtual_fonts.insert(idx as u16, Arc::new(vf));
                    self.loaded_virtual_fonts += 1;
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
        let key = self.resolve(key);
        self.dynamic_tfms
            .get(key.tfm_id as usize)
            .map(|a| a.as_ref())
            .unwrap_or_else(|| &self.fonts[key.style as usize])
    }

    #[inline]
    pub fn glyph(&self, key: FontKey, code: u8) -> GlyphMetrics {
        self.tfm_for_key(key).glyph_metrics(code, key.size_sp)
    }

    /// Interword glue (`\fontdimen` 2–4, as assigned if they were).
    #[inline]
    pub fn space_glue(&self, key: FontKey) -> GlueSpec {
        let key = self.resolve(key);
        let g = self.tfm_for_key(key).space_glue(key.size_sp);
        if self.slots.get(key.tfm_id as usize).is_some_and(|d| d.params.is_empty()) {
            return g;
        }
        GlueSpec::new(
            self.param_override(key.tfm_id, 2).unwrap_or(g.width),
            self.param_override(key.tfm_id, 3).unwrap_or(g.stretch),
            self.param_override(key.tfm_id, 4).unwrap_or(g.shrink),
        )
    }

    #[inline]
    pub fn em_quad(&self, key: FontKey) -> Scaled {
        let key = self.resolve(key);
        self.param_override(key.tfm_id, 6)
            .unwrap_or_else(|| self.tfm_for_key(key).quad(key.size_sp))
    }

    #[inline]
    pub fn ex_height(&self, key: FontKey) -> Scaled {
        let key = self.resolve(key);
        self.param_override(key.tfm_id, 5)
            .unwrap_or_else(|| self.tfm_for_key(key).x_height(key.size_sp))
    }
}

fn infer_style_from_tfm_name(name: &str) -> FontStyle {
    let n = name.to_ascii_lowercase();
    if n.contains("biolinumtbi") {
        FontStyle::BoldItalic
    } else if n.contains("biolinumtb") {
        FontStyle::Bold
    } else if n.contains("biolinumti") {
        FontStyle::Italic
    } else if n.contains("biolinum") {
        FontStyle::Roman
    } else if n.contains("bxti") || n.contains("bi") {
        FontStyle::BoldItalic
    } else if n.contains("bx")
        || n.contains("bf")
        || n.contains("ptmb")
        || n.contains("phvb")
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

    fn real_tfm(name: &str) -> Vec<u8> {
        let vfs = NativeVfs::new(".");
        vfs.read_tfm(name)
            .unwrap_or_else(|| panic!("{name}.tfm from TeX Live"))
            .to_vec()
    }

    /// Call every accessor of a parsed font for every code.
    fn exercise(t: &TfmFont) -> i64 {
        let at = Scaled::from_pt_int(10);
        let mut acc = 0i64;
        for c in 0..=255u8 {
            let g = t.glyph_metrics(c, at);
            acc += (g.width.sp() as i64) + (g.height.sp() as i64) + (g.italic.sp() as i64);
            acc += t.glyph_metrics_checked(c, at).is_some() as i64;
            acc += t.next_larger(c).map_or(0, |n| n as i64);
            acc += t.extensible_recipe(c).map_or(0, |r| r.rep as i64);
            for d in 0..=255u8 {
                acc += t.lig_kern(c, d, at).is_some() as i64;
            }
        }
        for i in 0..40 {
            acc += t.font_dimen(i, at).sp() as i64;
        }
        acc + t.space_glue(at).width.sp() as i64 + t.design_size().sp() as i64
    }

    #[test]
    fn cmex10_exposes_next_larger_chains_and_extensible_recipes() {
        let t = TfmFont::parse("cmex10", &real_tfm("cmex10")).expect("cmex10");
        // tftopl: (CHARACTER O 0 ... (NEXTLARGER O 20)), O 20 -> O 22.
        assert_eq!(t.next_larger(0o0), Some(0o20));
        assert_eq!(t.next_larger(0o20), Some(0o22));
        assert_eq!(t.extensible_recipe(0o20), None);
        // (CHARACTER O 60 (VARCHAR (TOP O 60) (BOT O 100) (REP O 102)))
        assert_eq!(
            t.extensible_recipe(0o60),
            Some(ExtensibleRecipe {
                top: Some(0o60),
                mid: None,
                bot: Some(0o100),
                rep: 0o102,
            })
        );
        assert_eq!(t.next_larger(0o60), None);
        // (CHARACTER O 70 (VARCHAR (TOP O 70) (MID O 74) (BOT O 72) (REP O 76)))
        assert_eq!(
            t.extensible_recipe(0o70),
            Some(ExtensibleRecipe {
                top: Some(0o70),
                mid: Some(0o74),
                bot: Some(0o72),
                rep: 0o76,
            })
        );
        // Every chain ends, and every link names an existing character.
        for c in 0..=255u8 {
            let mut cur = c;
            let mut steps = 0;
            while let Some(n) = t.next_larger(cur) {
                assert!(t.char_exists(n));
                cur = n;
                steps += 1;
                assert!(steps < 256);
            }
        }
        let cmr = TfmFont::parse("cmr10", &real_tfm("cmr10")).expect("cmr10");
        assert_eq!(cmr.next_larger(b'('), None);
        assert!(cmr.char_exists(b'A') && !cmr.char_exists(200));
        assert!(cmr
            .glyph_metrics_checked(200, Scaled::from_pt_int(10))
            .is_none());
    }

    /// Minimal valid TFM: characters `bc..=ec` all present with width index 1.
    fn tiny_tfm(bc: u16, ec: u16) -> Vec<u8> {
        let n = if bc <= ec { (ec - bc + 1) as usize } else { 0 };
        let (lh, nw, nh, nd, ni) = (2usize, 2usize, 1usize, 1usize, 1usize);
        let lf = 6 + lh + n + nw + nh + nd + ni;
        let mut v = Vec::new();
        for x in [lf, lh, bc as usize, ec as usize, nw, nh, nd, ni, 0, 0, 0, 0] {
            v.extend_from_slice(&(x as u16).to_be_bytes());
        }
        v.extend_from_slice(&0u32.to_be_bytes());
        v.extend_from_slice(&(10i32 << 20).to_be_bytes());
        for _ in 0..n {
            v.extend_from_slice(&[1, 0, 0, 0]);
        }
        v.extend_from_slice(&0i32.to_be_bytes());
        v.extend_from_slice(&(1i32 << 19).to_be_bytes());
        v.extend_from_slice(&[0; 12]);
        v
    }

    #[test]
    fn malformed_tfms_are_refused_with_reasons() {
        let ok = TfmFont::parse("t", &tiny_tfm(65, 66)).expect("tiny tfm");
        assert!(ok.char_exists(b'A') && !ok.char_exists(b'C'));

        // bc = 256, ec = 255 is TeX's spelling of "no characters" (it used to index
        // `char_info` out of bounds in `glyph_metrics`).
        let empty = TfmFont::parse("t", &tiny_tfm(256, 255)).expect("empty tfm");
        exercise(&empty);
        assert!(!empty.char_exists(0));

        let mut v = tiny_tfm(65, 66);
        v[24 + 8 + 4] = 9; // width index of 'B' beyond nw
        assert!(matches!(
            TfmFont::parse("t", &v),
            Err(TfmError::BadCharInfo { char_code: 66, .. })
        ));

        let mut v = tiny_tfm(65, 66);
        v[24 + 8 + 4 + 2] = TAG_LIST;
        v[24 + 8 + 4 + 3] = 66; // 'B' is its own next-larger
        assert_eq!(
            TfmFont::parse("t", &v).unwrap_err(),
            TfmError::CharListCycle { char_code: 66 }
        );

        let mut v = tiny_tfm(65, 66);
        v[24 + 8 + 8 + 4] = 0x20; // width[1] = 32.0, not a fix_word
        assert!(matches!(
            TfmFont::parse("t", &v),
            Err(TfmError::BadFixWord {
                table: "width",
                index: 1
            })
        ));

        let mut v = tiny_tfm(65, 66);
        v[24 + 5] = 0; // design size 10pt -> 0pt
        assert!(matches!(
            TfmFont::parse("t", &v),
            Err(TfmError::InvalidHeader(_))
        ));

        let mut v = tiny_tfm(65, 66);
        v[0] = 0x80; // lf >= 2^15
        assert!(matches!(
            TfmFont::parse("t", &v),
            Err(TfmError::InvalidHeader(_))
        ));
        assert!(matches!(
            TfmFont::parse("t", &tiny_tfm(65, 66)[..40]),
            Err(TfmError::LengthMismatch { .. })
        ));
        let e = TfmFont::parse("t", &v).unwrap_err();
        assert!(!e.to_string().is_empty());
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    /// Deterministic truncations, bit flips and overwrites of real TFMs: every mutant parses
    /// or fails cleanly, and every accepted mutant can be used without panicking.
    #[test]
    fn mutated_tfms_never_panic() {
        let mut rng = Rng(0x7f3d_1234_abcd_0042);
        for name in ["cmr10", "cmex10", "cmmi10"] {
            let good = real_tfm(name);
            exercise(&TfmFont::parse(name, &good).expect("real tfm"));
            for iter in 0..300 {
                let mut v = good.clone();
                match iter % 4 {
                    0 => v.truncate(rng.below(v.len())),
                    1 | 2 => {
                        for _ in 0..1 + rng.below(4) {
                            let p = rng.below(v.len());
                            v[p] ^= 1 << rng.below(8);
                        }
                    }
                    _ => {
                        let p = rng.below(v.len() - 4);
                        v[p..p + 4].fill([0x00, 0xff, 0x7f, 0x80][rng.below(4)]);
                    }
                }
                if let Ok(t) = TfmFont::parse(name, &v) {
                    exercise(&t);
                }
            }
        }
    }

    #[test]
    fn font_system_reports_missing_and_bad_files() {
        let vfs = ferritex_vfs::MemoryVfs::new();
        let mut bad = real_tfm("cmr10");
        bad.truncate(100);
        vfs.insert_tfm("cmr10", bad);
        vfs.insert_vf("cmbx10", vec![247, 202, 0]);
        let mut fs = FontSystem::load_from_vfs(&vfs);
        let issues = fs.take_load_issues();
        assert!(
            matches!(&issues[0], FontLoadIssue::BadTfm { font, error: TfmError::LengthMismatch { .. } } if font == "cmr10")
        );
        assert!(issues.iter().any(|i| *i
            == FontLoadIssue::MissingTfm {
                font: "cmmi10".into()
            }));
        assert!(fs.load_issues().is_empty());
        let _ = fs.declare_font("cmbx10", None, None, &vfs);
        let issues = fs.take_load_issues();
        assert!(issues
            .iter()
            .any(|i| matches!(i, FontLoadIssue::BadVf { font, .. } if font == "cmbx10")));
        assert!(issues[0].to_string().contains("cmbx10"));
    }

    /// Opt-in sweep: `FERRITEX_TFM_SWEEP=/usr/share/texlive cargo test --release -p
    /// ferritex-fonts -- --ignored tfm_sweep --nocapture` parses every `.tfm` below the
    /// directory and lists the rejected ones (compare with `tftopl`).
    #[test]
    #[ignore]
    fn tfm_sweep() {
        let root = std::env::var("FERRITEX_TFM_SWEEP").expect("set FERRITEX_TFM_SWEEP");
        let mut stack = vec![std::path::PathBuf::from(root)];
        let (mut ok, mut bad) = (0usize, 0usize);
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in rd.flatten() {
                let p = e.path();
                // `file_type` does not follow symlinks, so symlink cycles cannot trap the walk.
                let Ok(ft) = e.file_type() else { continue };
                if ft.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "tfm") {
                    let bytes = std::fs::read(&p).unwrap_or_default();
                    match TfmFont::parse("x", &bytes) {
                        Ok(t) => {
                            ok += 1;
                            let _ = t.next_larger(0);
                        }
                        Err(err) => {
                            bad += 1;
                            println!("REJECTED {} : {err}", p.display());
                        }
                    }
                }
            }
        }
        println!("tfm sweep: {ok} accepted, {bad} rejected");
    }
}
