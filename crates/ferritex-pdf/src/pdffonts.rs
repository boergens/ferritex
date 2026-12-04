//! Fonts in the PDF: one embedded Type 1 font per TeX font actually used, found through
//! pdftex.map like pdfTeX does. Characters are drawn by glyph name with an encoding built
//! from the glyphs a document uses (`/Differences`), so every glyph in the font program is
//! reachable; widths come from the font program; a ToUnicode CMap makes text extractable.
//! Characters a font lacks are composed (accents, Ł) or taken from the math fonts.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::{Arc, OnceLock, RwLock};

use ferritex_core::FontKey;
use ferritex_fonts::{FontSystem, ParsedPfb, TfmFont};
use ferritex_vfs::VirtualFileSystem;

use crate::glyph_unicode::glyph_unicode;
use crate::glyphs::{candidates, combining_to_spacing, decompose, spacing_mark, AccentPos};
use crate::type1::Type1Program;
use ferritex_core::math_glyphs::raw_glyph_code;
use ferritex_fonts::VfOp;

/// Fonts tried, in order, for characters the run's own font cannot draw.
const FALLBACK_FAMILIES: &[&str] = &["cmmi", "cmsy", "cmr", "cmex", "msam", "msbm", "cmtt"];
const CM_DESIGN_SIZES: &[u32] = &[5, 6, 7, 8, 9, 10, 12, 17];
const HEX: &[u8; 16] = b"0123456789ABCDEF";

type ParsedFontPair = (Arc<ParsedPfb>, Arc<Type1Program>);
type FontProgramCache = HashMap<(String, usize, u64), ParsedFontPair>;

static PARSED_FONT_CACHE: OnceLock<RwLock<FontProgramCache>> = OnceLock::new();

#[inline]
fn fast_hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let (chunks, rem) = bytes.as_chunks::<8>();
    for c in chunks {
        let w = u64::from_le_bytes(*c);
        h = (h ^ w).wrapping_mul(0x0100_0000_01b3);
    }
    for &b in rem {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn parse_font_program(ps: String, bytes: &[u8]) -> Option<(String, Arc<ParsedPfb>, Arc<Type1Program>)> {
    let cache = PARSED_FONT_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    let key = (ps.clone(), bytes.len(), fast_hash_bytes(bytes));
    if let Some((pfb, prog)) = cache.read().unwrap().get(&key).cloned() {
        return Some((ps, pfb, prog));
    }
    let pfb = Arc::new(ParsedPfb::parse(bytes).ok()?);
    let program = Arc::new(Type1Program::parse(&pfb)?);
    {
        let mut w = cache.write().unwrap();
        if w.len() >= 256 {
            w.clear();
        }
        w.insert(key, (Arc::clone(&pfb), Arc::clone(&program)));
    }
    Some((ps, pfb, program))
}

type FontFileBytes = Option<(String, Arc<[u8]>)>;
type LoadedFontResult = Option<(String, Arc<ParsedPfb>, Arc<Type1Program>)>;

#[cfg(not(target_arch = "wasm32"))]
fn parse_font_programs(files: Vec<FontFileBytes>) -> Vec<LoadedFontResult> {
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = files.len().div_ceil(2).min(avail).min(16);
    if workers <= 1 || files.len() < 3 {
        return files
            .into_iter()
            .map(|f| f.and_then(|(ps, b)| parse_font_program(ps, &b)))
            .collect();
    }
    ferritex_core::par_chunks(
        &files,
        workers,
        ferritex_core::WORKER_STACK_SMALL,
        |_, c| {
            c.iter()
                .map(|f| f.as_ref().and_then(|(ps, b)| parse_font_program(ps.clone(), b)))
                .collect::<Vec<_>>()
        },
    )
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(target_arch = "wasm32")]
fn parse_font_programs(files: Vec<FontFileBytes>) -> Vec<LoadedFontResult> {
    files
        .into_iter()
        .map(|f| f.and_then(|(ps, b)| parse_font_program(ps, &b)))
        .collect()
}

type PackedFontAndCmap = (Vec<u8>, usize, usize, usize, Vec<u8>);

/// The subsetted font program of `f`, packed for `/FontFile` (zlib, with the incompressible
/// eexec part stored), its Length1/2/3 (the decoded segment sizes, PDF 1.7 §9.9), and its
/// Flate-compressed `/ToUnicode` CMap stream.
fn packed_font_program(f: &EmbeddedFont) -> PackedFontAndCmap {
    let keep: BTreeSet<String> = f.codes.iter().flatten().cloned().collect();
    let (data, l1, l2, l3) = crate::type1::subset_program(&f.pfb, &f.program, &keep)
        .unwrap_or_else(|| {
            (
                f.pfb.raw_stream.clone(),
                f.pfb.length1,
                f.pfb.length2,
                f.pfb.length3,
            )
        });
    let (p1, rest) = data.split_at(l1.min(data.len()));
    let (p2, p3) = rest.split_at(l2.min(rest.len()));
    let packed = ferritex_core::zlib_compress_parts(&[(p1, true), (p2, false), (p3, true)]);
    let cmap = ferritex_core::zlib_compress(to_unicode_cmap(&f.unicode).as_bytes());
    (packed, l1, l2, l3, cmap)
}

#[cfg(not(target_arch = "wasm32"))]
fn packed_font_programs(fonts: &[EmbeddedFont]) -> Vec<PackedFontAndCmap> {
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = fonts.len().div_ceil(2).min(avail).min(16);
    if workers <= 1 || fonts.len() < 3 {
        return fonts.iter().map(packed_font_program).collect();
    }
    ferritex_core::par_chunks(
        fonts,
        workers,
        ferritex_core::WORKER_STACK_SMALL,
        |_, c| c.iter().map(packed_font_program).collect::<Vec<_>>(),
    )
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(target_arch = "wasm32")]
fn packed_font_programs(fonts: &[EmbeddedFont]) -> Vec<PackedFontAndCmap> {
    fonts.iter().map(packed_font_program).collect()
}

struct EmbeddedFont {
    alias: String,
    ps_name: String,
    pfb: Arc<ParsedPfb>,
    program: Arc<Type1Program>,
    /// Glyph name for each PDF code (our own encoding).
    codes: Vec<Option<String>>,
    by_name: HashMap<String, u8>,
    unicode: Vec<Option<String>>,
    /// pdfTeX's descriptor metrics from the TFM, in 1/1000 em: Ascent (height of `h`),
    /// Descent (depth of `y`), CapHeight (`H`), XHeight and StemV (width of `.` / 3).
    tfm_dims: Option<[f64; 5]>,
}

/// Descriptor values as pdfTeX's writefont.c presets them from the TFM.
fn tfm_descriptor_dims(tfm: &TfmFont) -> [f64; 5] {
    let em = ferritex_core::Scaled::from_pt_int(1000);
    let pt = |c: u8, f: fn(&ferritex_fonts::GlyphMetrics) -> ferritex_core::Scaled| {
        tfm.glyph_metrics_checked(c, em)
            .map(|g| f(&g).to_pt_f64().round())
            .unwrap_or(0.0)
    };
    let ascent = pt(b'h', |g| g.height);
    let descent = -pt(b'y', |g| g.depth);
    let cap = pt(b'H', |g| g.height);
    let xh = tfm.x_height(em).to_pt_f64().round();
    let stemv = (pt(b'.', |g| g.width) / 3.0).round();
    [ascent, descent.min(0.0), cap, xh, stemv]
}

impl EmbeddedFont {
    fn code_for(&mut self, glyph: &str, text: &str) -> Option<u8> {
        if let Some(&c) = self.by_name.get(glyph) {
            if self.unicode[c as usize].is_none() && !text.is_empty() {
                self.unicode[c as usize] = Some(text.to_string());
            }
            return Some(c);
        }
        if !self.program.has_glyph(glyph) {
            return None;
        }
        // Keep the font's built-in code when it is free (pdfTeX-compatible codes for CM),
        // else take the next free one.
        let code = self
            .program
            .builtin_code(glyph)
            .filter(|&c| self.codes[c as usize].is_none())
            .or_else(|| (1..=255u8).find(|&c| c != 32 && self.codes[c as usize].is_none()))?;
        self.codes[code as usize] = Some(glyph.to_string());
        self.by_name.insert(glyph.to_string(), code);
        if !text.is_empty() {
            self.unicode[code as usize] = Some(text.to_string());
        }
        Some(code)
    }

    #[inline]
    fn width(&self, glyph: &str) -> f64 {
        self.program.widths.get(glyph).copied().unwrap_or(500.0)
    }
}

#[derive(Clone, Copy)]
struct Placed {
    font: usize,
    code: u8,
    /// Offset from the character's origin, in 1/1000 em.
    dx: f64,
    dy: f64,
}

#[derive(Clone)]
struct Resolved {
    glyphs: Vec<Placed>,
    advance: f64,
}

pub struct PdfFonts<'a> {
    fonts: Option<&'a FontSystem>,
    vfs: Option<&'a dyn VirtualFileSystem>,
    embedded: Vec<EmbeddedFont>,
    by_tfm: HashMap<String, Option<usize>>,
    tfm_ids: HashMap<String, u32>,
    key_tfm_cache: HashMap<(u8, u16, i32), (Arc<str>, u32, Option<u16>)>,
    memo: HashMap<(u32, u16, char), Option<u32>>,
    resolved: Vec<Resolved>,
    /// Characters no available font could draw (for a warning).
    pub missing: BTreeSet<(String, char)>,
    /// Whether any font could not be embedded (base-14 fallback in use).
    fallback_base14: bool,
}

impl<'a> PdfFonts<'a> {
    pub fn new(fonts: Option<&'a FontSystem>, vfs: Option<&'a dyn VirtualFileSystem>) -> Self {
        Self {
            fonts,
            vfs,
            embedded: Vec::new(),
            by_tfm: HashMap::new(),
            tfm_ids: HashMap::new(),
            key_tfm_cache: HashMap::new(),
            memo: HashMap::new(),
            resolved: Vec::new(),
            missing: BTreeSet::new(),
            fallback_base14: false,
        }
    }

    pub(crate) fn collect_preload_tfms(&self, key: FontKey, out: &mut Vec<String>) {
        let primary = self.run_tfm_name(key);
        if !out.contains(&primary) {
            out.push(primary);
        }
        if let Some(fs) = self.fonts {
            let resolved = fs.resolve(key);
            if let Some(vf) = fs.virtual_font(resolved.tfm_id) {
                let mut ids: Vec<u32> = vf.subfonts.keys().copied().collect();
                ids.sort_unstable();
                for id in ids {
                    if let Some(sub) = vf.subfonts.get(&id) {
                        if !out.contains(&sub.tfm_name) {
                            out.push(sub.tfm_name.clone());
                        }
                    }
                }
            }
        }
    }

    /// The TFM a glyph run is set in (the real font behind a virtual font).
    fn run_tfm_name(&self, key: FontKey) -> String {
        let Some(fs) = self.fonts else {
            return default_tfm_for_style(key);
        };
        let key = fs.resolve(key);
        if let Some(vf) = fs.virtual_font(key.tfm_id) {
            if let Some(sub) = vf.default_subfont.and_then(|id| vf.subfonts.get(&id)) {
                return sub.tfm_name.clone();
            }
        }
        let name = fs.slot_tfm_name(key.tfm_id);
        if name == "nullfont" || name.is_empty() {
            default_tfm_for_style(key)
        } else {
            name.to_string()
        }
    }

    #[inline]
    fn resolve_key_tfm(&mut self, key: FontKey) -> (Arc<str>, u32, Option<u16>) {
        let k = (key.style as u8, key.tfm_id, key.size_sp.sp());
        if let Some(hit) = self.key_tfm_cache.get(&k) {
            return (Arc::clone(&hit.0), hit.1, hit.2);
        }
        let vf_slot = self.fonts.and_then(|fs| {
            let rk = fs.resolve(key);
            fs.virtual_font(rk.tfm_id).map(|_| rk.tfm_id)
        });
        let tfm = self.run_tfm_name(key);
        let next_id = self.tfm_ids.len() as u32;
        let tfm_id = *self.tfm_ids.entry(tfm.clone()).or_insert(next_id);
        let arc: Arc<str> = Arc::from(tfm.into_boxed_str());
        self.key_tfm_cache.insert(k, (Arc::clone(&arc), tfm_id, vf_slot));
        (arc, tfm_id, vf_slot)
    }

    fn load(&mut self, tfm: &str) -> Option<usize> {
        if let Some(r) = self.by_tfm.get(tfm) {
            return *r;
        }
        let parsed = self
            .vfs
            .and_then(|v| v.read_pfb_for_tfm(tfm))
            .and_then(|(ps, bytes)| parse_font_program(ps, &bytes));
        self.insert_loaded(tfm, parsed)
    }

    /// Load the font programs of `tfms` (in this order) ahead of time, parsing them on all
    /// cores; decrypting and reading the charstrings is most of the cost of a font.
    pub fn preload(&mut self, tfms: &[String]) {
        let Some(vfs) = self.vfs else { return };
        let mut todo: Vec<(&String, FontFileBytes)> = Vec::new();
        for t in tfms {
            if !self.by_tfm.contains_key(t.as_str()) && !todo.iter().any(|(n, _)| *n == t) {
                todo.push((t, vfs.read_pfb_for_tfm(t)));
            }
        }
        let parsed = parse_font_programs(
            todo.iter()
                .map(|(_, f)| f.as_ref().map(|(ps, b)| (ps.clone(), Arc::clone(b))))
                .collect(),
        );
        for ((t, _), p) in todo.iter().zip(parsed) {
            self.insert_loaded(t, p);
        }
    }

    fn insert_loaded(&mut self, tfm: &str, loaded: LoadedFontResult) -> Option<usize> {
        let tfm_dims = self
            .vfs
            .and_then(|v| v.read_tfm(tfm))
            .and_then(|b| TfmFont::parse(tfm, &b).ok())
            .map(|t| tfm_descriptor_dims(&t));
        let result = loaded.map(|(ps, pfb, program)| {
            // Two TFMs can map to one font program (e.g. ptmr8r and ptmr7t's base): share it.
            if let Some(i) = self.embedded.iter().position(|f| f.ps_name == ps) {
                return i;
            }
            let idx = self.embedded.len();
            self.embedded.push(EmbeddedFont {
                alias: format!("F{}", idx + 1),
                ps_name: if program.font_name.is_empty() {
                    ps
                } else {
                    program.font_name.clone()
                },
                pfb,
                program,
                codes: vec![None; 256],
                by_name: HashMap::new(),
                unicode: vec![None; 256],
                tfm_dims,
            });
            idx
        });
        self.by_tfm.insert(tfm.to_string(), result);
        result
    }

    /// Fallback fonts at the design size closest to the run's size.
    fn fallback_tfms(size_pt: f64) -> Vec<String> {
        let nearest = |sizes: &[u32]| -> u32 {
            let mut best = sizes[0];
            let mut best_d = ((best as f64) - size_pt).abs();
            for &sz in &sizes[1..] {
                let d = ((sz as f64) - size_pt).abs();
                if d < best_d {
                    best = sz;
                    best_d = d;
                }
            }
            best
        };
        let mut out = Vec::with_capacity(FALLBACK_FAMILIES.len() + 1);
        for fam in FALLBACK_FAMILIES {
            let sizes: &[u32] = match *fam {
                "cmex" | "msam" | "msbm" | "cmtt" => &[10],
                "cmsy" => &[5, 6, 7, 8, 9, 10],
                "cmmi" => &[5, 6, 7, 8, 9, 10, 12],
                _ => CM_DESIGN_SIZES,
            };
            let sz = nearest(sizes);
            out.push(format!("{fam}{sz}"));
        }
        out.push(String::from("psyr"));
        out
    }

    /// Find how to draw `ch` for a run set in `tfm` (id `tfm_id`) at `size_pt`; returns an
    /// index into `self.resolved`.
    fn resolve(
        &mut self,
        tfm_id: u32,
        vf_slot: Option<u16>,
        tfm: &str,
        size_pt: f64,
        ch: char,
    ) -> Option<u32> {
        let key = (tfm_id, vf_slot.unwrap_or(u16::MAX), ch);
        if let Some(r) = self.memo.get(&key) {
            return *r;
        }
        if let Some(code) = raw_glyph_code(ch) {
            // Virtual-font packet expansion (e.g. `nxlmi03.vf` -> `LibertineMathMI` / `NewTXMI`):
            // map the virtual character code through its DVI packet to the real Type 1 subfont.
            let vf_expanded = vf_slot.and_then(|slot| {
                let fs = self.fonts?;
                let vf = fs.virtual_font(slot)?;
                let em = ferritex_core::Scaled::from_pt_int(1000);
                let ops = vf.expand_char(code, em, |_, _, _| ferritex_core::Scaled::from_pt_int(500))?;
                let mut vf_key = fs.slot_font_key(slot);
                vf_key.size_sp = em;
                let vf_adv = fs.glyph(vf_key, code).width.to_pt_f64();
                Some((ops, vf_adv))
            });
            let mut found = vf_expanded.and_then(|(ops, vf_adv)| {
                let mut placed = Vec::with_capacity(ops.len());
                let mut single_w = None;
                for op in ops {
                    if let VfOp::Glyph {
                        subfont_tfm,
                        char_code,
                        dx,
                        dy,
                        ..
                    } = op
                    {
                        let fi = self.load(&subfont_tfm)?;
                        let font = &mut self.embedded[fi];
                        let name = font
                            .program
                            .builtin
                            .iter()
                            .find(|(c, _)| *c == char_code)
                            .map(|(_, n)| n.clone())?;
                        let text = glyph_unicode(&subfont_tfm, &name);
                        let pdf_code = font.code_for(&name, text.as_deref().unwrap_or(""))?;
                        if placed.is_empty() {
                            single_w = Some(font.width(&name));
                        } else {
                            single_w = None;
                        }
                        placed.push(Placed {
                            font: fi,
                            code: pdf_code,
                            dx: dx.to_pt_f64(),
                            dy: -dy.to_pt_f64(),
                        });
                    }
                }
                if placed.is_empty() {
                    return None;
                }
                let advance = if vf_adv > 0.0 {
                    vf_adv
                } else {
                    single_w.unwrap_or(500.0)
                };
                Some(Resolved {
                    glyphs: placed,
                    advance,
                })
            });
            // Direct TFM code (math typesetting): the font program's built-in encoding names it;
            // the ToUnicode text is pdfTeX's (glyphtounicode.tex + AGL uni/u names).
            if found.is_none() {
                found = self.load(tfm).and_then(|fi| {
                    let font = &mut self.embedded[fi];
                    let name = font
                        .program
                        .builtin
                        .iter()
                        .find(|(c, _)| *c == code)
                        .map(|(_, n)| n.clone())?;
                    let text = glyph_unicode(tfm, &name);
                    let pdf_code = font.code_for(&name, text.as_deref().unwrap_or(""))?;
                    Some(Resolved {
                        glyphs: vec![Placed {
                            font: fi,
                            code: pdf_code,
                            dx: 0.0,
                            dy: 0.0,
                        }],
                        advance: font.width(&name),
                    })
                });
            }
            let idx = match found {
                Some(r) => {
                    self.resolved.push(r);
                    Some((self.resolved.len() - 1) as u32)
                }
                None => {
                    self.missing.insert((tfm.to_string(), ch));
                    None
                }
            };
            self.memo.insert(key, idx);
            return idx;
        }
        // Text extraction gives a ligature's letters (as pdfTeX's ToUnicode does for the
        // `fi`, `ffl`, ... glyphs), and spacing modifiers for raw combining accents.
        let text = match ligature_letters(ch) {
            Some(letters) => letters.to_string(),
            None => combining_to_spacing(ch).unwrap_or(ch).to_string(),
        };
        // Math layout still places big operators and radicals like baseline glyphs, while the
        // cmex/cmsy versions hang below the baseline (TeX centres them on the axis). Until math
        // layout does that, take these few from the Symbol font, which sits on the baseline.
        let baseline_symbol = matches!(
            ch,
            '\u{2211}' | '\u{220F}' | '\u{222B}' | '\u{222E}' | '\u{221A}' | '\u{22C0}'
                | '\u{22C1}' | '\u{22C2}' | '\u{22C3}'
        );
        let names = candidates(ch);

        // Fast check: try the primary font first without building the fallback list!
        if !baseline_symbol {
            if let Some(fi) = self.load(tfm) {
                for name in &names {
                    if let Some(code) = self.embedded[fi].code_for(name, &text) {
                        let w = self.embedded[fi].width(name);
                        self.resolved.push(Resolved {
                            glyphs: vec![Placed {
                                font: fi,
                                code,
                                dx: 0.0,
                                dy: 0.0,
                            }],
                            advance: w,
                        });
                        let idx = Some((self.resolved.len() - 1) as u32);
                        self.memo.insert(key, idx);
                        return idx;
                    }
                }
                if let Some(r) = self.compose(fi, ch) {
                    self.resolved.push(r);
                    let idx = Some((self.resolved.len() - 1) as u32);
                    self.memo.insert(key, idx);
                    return idx;
                }
            }
        }

        let mut order: Vec<String> = Vec::new();
        if baseline_symbol {
            order.push(String::from("psyr"));
            order.push(tfm.to_string());
        }
        if matches!(ch, '\u{00AB}' | '\u{00BB}' | '\u{2039}' | '\u{203A}') {
            // T1 CM-Super (`sfrm1000.pfb`, `sfti1000.pfb`, `sfbx1000.pfb`, ...) provides
            // native `guillemotleft`/`guillemotright` matching Computer Modern style & slant.
            let t_low = tfm.to_ascii_lowercase();
            let primary_ec = if t_low.contains("bxti") || t_low.contains("bi") {
                "ecbi1000"
            } else if t_low.contains("ti") || t_low.contains("sl") {
                "ecti1000"
            } else if t_low.contains("bx") || t_low.contains("bf") {
                "ecbx1000"
            } else if t_low.contains("ss") {
                "ecss1000"
            } else if t_low.contains("tt") {
                "ectt1000"
            } else {
                "ecrm1000"
            };
            order.push(String::from(primary_ec));
            if primary_ec != "ecrm1000" {
                order.push(String::from("ecrm1000"));
            }
        }
        order.extend(
            Self::fallback_tfms(size_pt)
                .into_iter()
                .filter(|f| f != tfm && !(baseline_symbol && f == "psyr")),
        );

        let mut found: Option<Resolved> = None;
        'fonts: for f_tfm in &order {
            let Some(fi) = self.load(f_tfm) else { continue };
            for name in &names {
                if let Some(code) = self.embedded[fi].code_for(name, &text) {
                    let w = self.embedded[fi].width(name);
                    found = Some(Resolved {
                        glyphs: vec![Placed {
                            font: fi,
                            code,
                            dx: 0.0,
                            dy: 0.0,
                        }],
                        advance: w,
                    });
                    break 'fonts;
                }
            }
            if f_tfm == tfm {
                if let Some(r) = self.compose(fi, ch) {
                    found = Some(r);
                    break 'fonts;
                }
            }
        }
        if found.is_none()
            && matches!(ch, '\u{00AB}' | '\u{00BB}' | '\u{2039}' | '\u{203A}')
        {
            // OT1 fallback when T1 `ec*` fonts are unavailable (e.g. CM-only VFS / WASM):
            // compose tightly kerned `<`/`>` from `cmmi` (or primary font) with guillemet ToUnicode.
            let is_left = matches!(ch, '\u{00AB}' | '\u{2039}');
            let is_double = matches!(ch, '\u{00AB}' | '\u{00BB}');
            let gname = if is_left { "less" } else { "greater" };
            let mut src_cands = Vec::with_capacity(order.len() + 1);
            src_cands.push(tfm.to_string());
            src_cands.extend(order.iter().cloned());
            for f_tfm in &src_cands {
                let Some(fi) = self.load(f_tfm) else { continue };
                let single_tou = if is_double { "" } else { text.as_str() };
                if let Some(code) = self.embedded[fi].code_for(gname, single_tou) {
                    if is_double {
                        found = Some(Resolved {
                            glyphs: vec![
                                Placed {
                                    font: fi,
                                    code,
                                    dx: 0.0,
                                    dy: -35.0,
                                },
                                Placed {
                                    font: fi,
                                    code,
                                    dx: 260.0,
                                    dy: -35.0,
                                },
                            ],
                            advance: 550.0,
                        });
                    } else {
                        found = Some(Resolved {
                            glyphs: vec![Placed {
                                font: fi,
                                code,
                                dx: 0.0,
                                dy: -35.0,
                            }],
                            advance: 380.0,
                        });
                    }
                    break;
                }
            }
        }
        let idx = match found {
            Some(r) => {
                self.resolved.push(r);
                Some((self.resolved.len() - 1) as u32)
            }
            None => {
                self.missing.insert((tfm.to_string(), ch));
                None
            }
        };
        self.memo.insert(key, idx);
        idx
    }

    /// TeX's \accent (tex.web §1123–§1125) with font-program widths: the accent is centred
    /// over the base, shifted for the slant, and raised by the difference between the base's
    /// height and the x-height. Heights come from the TFM when the font is Computer Modern.
    fn compose(&mut self, fi: usize, ch: char) -> Option<Resolved> {
        if let Some(letters) = ligature_letters(ch) {
            let font = &mut self.embedded[fi];
            let mut glyphs = Vec::new();
            let mut x = 0.0;
            for l in letters.chars() {
                let name = l.to_string();
                let code = font.code_for(&name, &name)?;
                glyphs.push(Placed {
                    font: fi,
                    code,
                    dx: x,
                    dy: 0.0,
                });
                x += font.width(&name);
            }
            return Some(Resolved { glyphs, advance: x });
        }
        if matches!(ch, 'Ł' | 'ł') {
            let base = if ch == 'Ł' { "L" } else { "l" };
            let font = &mut self.embedded[fi];
            let b = font.code_for(base, base)?;
            let s = font.code_for("suppress", "")?;
            let w = font.width(base);
            let dx = if ch == 'Ł' { -40.0 } else { 0.0 };
            return Some(Resolved {
                glyphs: vec![
                    Placed {
                        font: fi,
                        code: s,
                        dx,
                        dy: 0.0,
                    },
                    Placed {
                        font: fi,
                        code: b,
                        dx: 0.0,
                        dy: 0.0,
                    },
                ],
                advance: w,
            });
        }
        let (base_ch, accent, pos) = decompose(ch)?;
        let base_name: String = match base_ch {
            'i' => String::from("dotlessi"),
            'j' => String::from("dotlessj"),
            c => c.to_string(),
        };
        let mark = spacing_mark(accent).map(|m| m.to_string()).unwrap_or_default();
        let (h, xh, slant) = self.tfm_vertical_metrics(fi, &base_name);
        let font = &mut self.embedded[fi];
        let base_name = if font.program.has_glyph(&base_name) {
            base_name
        } else {
            base_ch.to_string()
        };
        let b = font.code_for(&base_name, &base_ch.to_string())?;
        let a = font.code_for(accent, &mark)?;
        let wb = font.width(&base_name);
        let wa = font.width(accent);
        let (dx, dy) = match pos {
            AccentPos::Above => ((wb - wa) / 2.0 + (h - xh) * slant, (h - xh).max(0.0)),
            AccentPos::Below => ((wb - wa) / 2.0, 0.0),
        };
        Some(Resolved {
            glyphs: vec![
                Placed {
                    font: fi,
                    code: b,
                    dx: 0.0,
                    dy: 0.0,
                },
                Placed {
                    font: fi,
                    code: a,
                    dx,
                    dy,
                },
            ],
            advance: wb,
        })
    }

    /// Height of a base glyph, the font's x-height and slant, in 1/1000 em, from the TFM of a
    /// Computer Modern font (whose built-in codes are the TFM codes). Falls back to CM values.
    fn tfm_vertical_metrics(&self, fi: usize, base: &str) -> (f64, f64, f64) {
        let font = &self.embedded[fi];
        let default_h = if base.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            683.0
        } else {
            431.0
        };
        let slant = font.program.italic_angle.to_radians().tan().abs()
            * if font.program.italic_angle < 0.0 {
                1.0
            } else {
                -1.0
            };
        let (Some(fs), Some(code)) = (self.fonts, font.program.builtin_code(base)) else {
            return (default_h, 431.0, slant);
        };
        let tfm_name = self
            .by_tfm
            .iter()
            .find(|(_, v)| **v == Some(fi))
            .map(|(k, _)| k.clone());
        let Some(tfm_name) = tfm_name else {
            return (default_h, 431.0, slant);
        };
        let slot = (0..fs.slots().len() as u16).find(|&s| fs.slot_tfm_name(s) == tfm_name);
        let Some(slot) = slot else {
            return (default_h, 431.0, slant);
        };
        let key = fs.slot_font_key(slot);
        let at = ferritex_core::Scaled::from_pt_int(1000);
        let mut k = key;
        k.size_sp = at;
        let gm = fs.glyph(k, code);
        let xh = fs.ex_height(k).to_pt_f64();
        (gm.height.to_pt_f64(), if xh > 0.0 { xh } else { 431.0 }, slant)
    }

    /// Pre-resolve a `FontKey`'s TFM mapping and embedded font slot in deterministic page order
    /// so Phase-2 workers can borrow `PdfFonts` immutably.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn ensure_key_loaded(&mut self, key: FontKey) {
        if key.size_sp.to_bp_f64() <= 0.0 {
            return;
        }
        let (tfm, _, _) = self.resolve_key_tfm(key);
        if self.load(&tfm).is_none() && self.embedded.is_empty() {
            self.fallback_base14 = true;
        }
    }

    /// Pre-resolve `(key, ch)` in deterministic page `0..N` first-occurrence order so glyph codes
    /// (`/Differences`), fallback TFMs, and `ToUnicode` mappings match single-threaded emission
    /// bit-for-bit.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn ensure_glyph_resolved(&mut self, key: FontKey, ch: char) {
        let size = key.size_sp.to_bp_f64();
        if size <= 0.0 || ch == ' ' {
            return;
        }
        let (tfm, tfm_id, vf_slot) = self.resolve_key_tfm(key);
        if self.load(&tfm).is_none() && self.embedded.is_empty() {
            self.fallback_base14 = true;
            return;
        }
        let _ = self.resolve(tfm_id, vf_slot, &tfm, size, ch);
    }

    /// Emit a glyph run: one text object, glyphs grouped into strings per font, every group
    /// placed absolutely; spaces become positioning gaps of the TFM's interword space.
    pub fn emit_run(
        &mut self,
        s: &mut String,
        used: &mut BTreeSet<usize>,
        key: FontKey,
        text: &str,
        x_bp: f64,
        y_bp: f64,
    ) {
        let size = key.size_sp.to_bp_f64();
        if size <= 0.0 || text.is_empty() {
            return;
        }
        let (tfm, tfm_id, vf_slot) = self.resolve_key_tfm(key);
        if self.load(&tfm).is_none() && self.embedded.is_empty() {
            self.fallback_base14 = true;
        } else {
            for ch in text.chars() {
                if ch != ' ' {
                    let _ = self.resolve(tfm_id, vf_slot, &tfm, size, ch);
                }
            }
        }
        self.emit_run_readonly(s, used, key, text, x_bp, y_bp);
    }

    /// Lock-free read-only glyph-run emission used by Phase-2 parallel page content-stream workers
    /// after Phase 1 has deterministically populated `key_tfm_cache` and `memo`.
    pub fn emit_run_readonly(
        &self,
        s: &mut String,
        used: &mut BTreeSet<usize>,
        key: FontKey,
        text: &str,
        x_bp: f64,
        y_bp: f64,
    ) {
        let size = key.size_sp.to_bp_f64();
        if size <= 0.0 || text.is_empty() {
            return;
        }
        let hz = 1.0 + (key.expand_permille as f64) / 1000.0;
        let k = (key.style as u8, key.tfm_id, key.size_sp.sp());
        let Some((tfm, tfm_id, vf_slot)) = self.key_tfm_cache.get(&k) else {
            return;
        };
        if self.by_tfm.get(tfm.as_ref()) == Some(&None) && self.embedded.is_empty() {
            // No Type 1 fonts available at all (no TeX Live): fall back to base-14 Times.
            let mut lit = Vec::with_capacity(text.len());
            for ch in text.chars() {
                lit.push(crate::win_ansi_byte(ch).unwrap_or(b'?'));
            }
            let mut lit_s = String::with_capacity(lit.len() + 8);
            crate::write_pdf_literal_bytes(&mut lit_s, &lit);
            s.push_str("BT /FB ");
            crate::push_f3(s, size);
            s.push_str(" Tf ");
            crate::push_f3(s, hz);
            s.push_str(" 0 0 1 ");
            crate::push_f3(s, x_bp);
            s.push(' ');
            crate::push_f3(s, y_bp);
            s.push(' ');
            s.push_str("Tm ");
            s.push_str(&lit_s);
            s.push_str(" Tj ET\n");
            return;
        }
        let tfm_id = *tfm_id;
        let vf_slot_key = vf_slot.unwrap_or(u16::MAX);
        let space_w = self
            .fonts
            .map(|fs| fs.space_glue(key).width.to_bp_f64())
            .filter(|w| *w > 0.0)
            .unwrap_or(size * 0.333);

        s.push_str("BT\n");
        if key.expand_permille != 0 {
            let _ = writeln!(s, "{:.1} Tz", hz * 100.0);
        }
        let mut cur_x = x_bp;
        let mut open: Option<usize> = None; // font index of the open hex string
        let mut cur_font: Option<usize> = None;
        let scale_factor = size * hz / 1000.0;
        let size_over_1000 = size / 1000.0;

        let flush = |s: &mut String, open: &mut Option<usize>| {
            if open.is_some() {
                s.push_str("> Tj\n");
                *open = None;
            }
        };

        for ch in text.chars() {
            if ch == ' ' {
                flush(s, &mut open);
                cur_x += space_w * hz;
                continue;
            }
            let Some(ri) = self.memo.get(&(tfm_id, vf_slot_key, ch)).copied().flatten() else {
                flush(s, &mut open);
                cur_x += size * 0.5 * hz;
                continue;
            };
            let r = &self.resolved[ri as usize];
            let advance = r.advance;
            let simple = r.glyphs.len() == 1 && r.glyphs[0].dx == 0.0 && r.glyphs[0].dy == 0.0;
            if simple {
                let g = r.glyphs[0];
                if open != Some(g.font) {
                    flush(s, &mut open);
                    if cur_font != Some(g.font) {
                        s.push('/');
                        s.push_str(&self.embedded[g.font].alias);
                        s.push(' ');
                        crate::push_f3(s, size);
                        s.push_str(" Tf\n");
                        cur_font = Some(g.font);
                    }
                    s.push_str("1 0 0 1 ");
                    crate::push_f3(s, cur_x);
                    s.push(' ');
                    crate::push_f3(s, y_bp);
                    s.push_str(" Tm\n<");
                    open = Some(g.font);
                    used.insert(g.font);
                }
                s.push(HEX[(g.code >> 4) as usize] as char);
                s.push(HEX[(g.code & 0x0f) as usize] as char);
            } else {
                flush(s, &mut open);
                let len = r.glyphs.len();
                for gi in 0..len {
                    let g = self.resolved[ri as usize].glyphs[gi];
                    if cur_font != Some(g.font) {
                        s.push('/');
                        s.push_str(&self.embedded[g.font].alias);
                        s.push(' ');
                        crate::push_f3(s, size);
                        s.push_str(" Tf\n");
                        cur_font = Some(g.font);
                        used.insert(g.font);
                    } else {
                        used.insert(g.font);
                    }
                    let gx = cur_x + g.dx * scale_factor;
                    let gy = y_bp + g.dy * size_over_1000;
                    s.push_str("1 0 0 1 ");
                    crate::push_f3(s, gx);
                    s.push(' ');
                    crate::push_f3(s, gy);
                    s.push_str(" Tm <");
                    s.push(HEX[(g.code >> 4) as usize] as char);
                    s.push(HEX[(g.code & 0x0f) as usize] as char);
                    s.push_str("> Tj\n");
                }
            }
            cur_x += advance * scale_factor;
        }
        flush(s, &mut open);
        if key.expand_permille != 0 {
            s.push_str("100 Tz\n");
        }
        s.push_str("ET\n");
    }

    /// Write every embedded font (font dict, descriptor, font file, ToUnicode) and return the
    /// object id of each font dictionary by index.
    pub fn write_fonts(
        &mut self,
        pdf: &mut Vec<u8>,
        offsets: &mut Vec<usize>,
    ) -> (Vec<usize>, Option<usize>) {
        let alloc = |offsets: &mut Vec<usize>| {
            offsets.push(0);
            offsets.len() - 1
        };
        let mut ids = Vec::with_capacity(self.embedded.len());
        // Subsetting, re-encrypting and compressing the font programs is independent per font:
        // do it across cores.
        let mut programs = packed_font_programs(&self.embedded).into_iter();
        for f in &self.embedded {
            // Subset tag: six capital letters derived from the glyph set (PDF 1.7 §9.6.4).
            let tag = {
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for n in f.codes.iter().flatten() {
                    for b in n.bytes().chain(std::iter::once(0)) {
                        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
                    }
                }
                let mut t = [0u8; 6];
                for (i, slot) in t.iter_mut().enumerate() {
                    *slot = b'A' + ((h >> (i * 5)) % 26) as u8;
                }
                String::from_utf8_lossy(&t).into_owned()
            };
            let ps_tagged = format!("{tag}+{}", f.ps_name);
            let font_id = alloc(offsets);
            let desc_id = alloc(offsets);
            let file_id = alloc(offsets);
            let tou_id = alloc(offsets);
            ids.push(font_id);

            let used: Vec<u8> = (0..=255u8).filter(|&c| f.codes[c as usize].is_some()).collect();
            let (first, last) = match (used.first(), used.last()) {
                (Some(&a), Some(&b)) => (a, b),
                _ => (32, 32),
            };
            let mut diffs = String::with_capacity(used.len() * 10);
            let mut prev: Option<u8> = None;
            for &c in &used {
                if prev.map_or(true, |p| p + 1 != c) {
                    let _ = write!(diffs, "{c} ");
                }
                diffs.push('/');
                diffs.push_str(f.codes[c as usize].as_deref().unwrap_or(".notdef"));
                diffs.push(' ');
                prev = Some(c);
            }
            let mut widths = String::with_capacity((last - first + 1) as usize * 6);
            for c in first..=last {
                let w = f.codes[c as usize].as_deref().map_or(0.0, |n| f.width(n));
                push_fmt_num(&mut widths, w);
                widths.push(' ');
            }

            offsets[font_id] = pdf.len();
            let dict = format!(
                "{font_id} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /{ps} /FirstChar {first} /LastChar {last} /Widths [ {widths}] /Encoding << /Type /Encoding /Differences [ {diffs}] >> /FontDescriptor {desc_id} 0 R /ToUnicode {tou_id} 0 R >>\nendobj\n",
                ps = ps_tagged
            );
            pdf.extend_from_slice(dict.as_bytes());

            let [x0, y0, x1, y1] = f.program.bbox;
            let [ascent, descent, cap, xh, stemv] = f.tfm_dims.unwrap_or([y1, y0, y1, 0.0, 80.0]);
            let xh_entry = if xh > 0.0 {
                format!(" /XHeight {}", fmt_num(xh))
            } else {
                String::new()
            };
            offsets[desc_id] = pdf.len();
            let desc = format!(
                "{desc_id} 0 obj\n<< /Type /FontDescriptor /FontName /{ps} /Flags 4 /FontBBox [{} {} {} {}] /ItalicAngle {} /Ascent {} /Descent {} /CapHeight {}{xh_entry} /StemV {} /FontFile {file_id} 0 R >>\nendobj\n",
                fmt_num(x0),
                fmt_num(y0),
                fmt_num(x1),
                fmt_num(y1),
                fmt_num(f.program.italic_angle),
                fmt_num(ascent),
                fmt_num(descent),
                fmt_num(cap),
                fmt_num(stemv),
                ps = ps_tagged
            );
            pdf.extend_from_slice(desc.as_bytes());

            offsets[file_id] = pdf.len();
            let (packed, l1, l2, l3, cmap) = programs.next().expect("one program per font");
            let hdr = format!(
                "{file_id} 0 obj\n<< /Length {} /Length1 {l1} /Length2 {l2} /Length3 {l3} /Filter /FlateDecode >>\nstream\n",
                packed.len()
            );
            pdf.extend_from_slice(hdr.as_bytes());
            pdf.extend_from_slice(&packed);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");

            offsets[tou_id] = pdf.len();
            let hdr = format!(
                "{tou_id} 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n",
                cmap.len()
            );
            pdf.extend_from_slice(hdr.as_bytes());
            pdf.extend_from_slice(&cmap);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");
        }
        let base14 = if self.fallback_base14 {
            let id = alloc(offsets);
            offsets[id] = pdf.len();
            let d = format!(
                "{id} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>\nendobj\n"
            );
            pdf.extend_from_slice(d.as_bytes());
            Some(id)
        } else {
            None
        };
        (ids, base14)
    }

    pub fn alias(&self, idx: usize) -> &str {
        &self.embedded[idx].alias
    }
}

fn default_tfm_for_style(key: FontKey) -> String {
    use ferritex_core::FontStyle::*;
    String::from(match key.style {
        Roman => "cmr10",
        Bold => "cmbx10",
        Italic => "cmti10",
        BoldItalic => "cmbxti10",
        Typewriter => "cmtt10",
        MathItalic => "cmmi10",
        MathSymbol => "cmsy10",
        MathExtension => "cmex10",
    })
}

fn push_fmt_num(out: &mut String, v: f64) {
    let r = (v * 1000.0).round() / 1000.0;
    if r.fract() == 0.0 {
        crate::push_i64(out, r as i64);
    } else {
        let _ = write!(out, "{r}");
    }
}

fn fmt_num(v: f64) -> String {
    let mut s = String::new();
    push_fmt_num(&mut s, v);
    s
}

/// The letters of a Unicode f-ligature (what TeX's ligatures ff, fi, fl, ffi, ffl are set as).
pub(crate) fn ligature_letters(ch: char) -> Option<&'static str> {
    Some(match ch {
        '\u{FB00}' => "ff",
        '\u{FB01}' => "fi",
        '\u{FB02}' => "fl",
        '\u{FB03}' => "ffi",
        '\u{FB04}' => "ffl",
        _ => return None,
    })
}

/// A ToUnicode CMap (Adobe Technical Note #5411) for one-byte codes.
fn to_unicode_cmap(unicode: &[Option<String>]) -> String {
    let entries: Vec<(usize, &str)> = unicode
        .iter()
        .enumerate()
        .filter_map(|(c, u)| u.as_deref().filter(|s| !s.is_empty()).map(|s| (c, s)))
        .collect();
    let mut s = String::with_capacity(320 + entries.len() * 14);
    s.push_str(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n",
    );
    for chunk in entries.chunks(100) {
        let _ = writeln!(s, "{} beginbfchar", chunk.len());
        for &(c, u) in chunk {
            s.push('<');
            s.push(HEX[(c >> 4) & 0x0f] as char);
            s.push(HEX[c & 0x0f] as char);
            s.push_str("> <");
            for unit in u.encode_utf16() {
                s.push(HEX[((unit >> 12) & 0x0f) as usize] as char);
                s.push(HEX[((unit >> 8) & 0x0f) as usize] as char);
                s.push(HEX[((unit >> 4) & 0x0f) as usize] as char);
                s.push(HEX[(unit & 0x0f) as usize] as char);
            }
            s.push_str(">\n");
        }
        s.push_str("endbfchar\n");
    }
    s.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend");
    s
}
