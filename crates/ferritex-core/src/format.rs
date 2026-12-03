use core::hash::Hasher;
use std::sync::Arc;

use crate::bytes::ByteReader;
use crate::eqtb::{
    BoxReg, BoxRegData, CatCode, CountReg, CsBinding, DimenReg, Eqtb, FontKey, FontStyle,
    MacroArena, MacroDef, MacroId, MuskipReg, SkipReg, Token, TokenKind, ToksReg,
};
use crate::hash::DetHasher;
use crate::hyphen::{read_str, write_i32, write_str, write_u16, write_u32, HyphenationDict};
use crate::interner::{CsId, SymbolInterner};
use crate::scaled::{GlueOrder, GlueSpec, Scaled};
use crate::span::{FileId, SourceSpan};

/// Layout version of `.rtexfmt` files, also spelled out in the last two bytes of the magic.
///
/// Bump it whenever the payload layout changes, and also whenever the meaning of stored
/// numbers changes without a layout change, in particular when `PrimId` variants in
/// `ferritex-vm` are inserted or reordered (primitive bindings are stored as raw `PrimId`
/// discriminants). Older files are then refused with a "regenerate it" message instead of
/// silently binding control sequences to the wrong primitives.
///
/// Version 5: muskips hold mu units (not sp), registers above 4095 moved to their own slots
/// (`eqtb::reg_slot`), and dimensions are computed with TeX's exact arithmetic.
/// Version 7: dedicated engine-private slots above 4096 for all LaTeX lengths, skips,
/// counters, kernel scratch registers, and `\newdimen`/`\newlength`/`\newbox` allocators.
pub const FORMAT_VERSION: u32 = 7;
const FORMAT_MAGIC: &[u8; 8] = b"FTXFMT07";
const FORMAT_MAGIC_FAMILY: &[u8; 6] = b"FTXFMT";
/// Magic, `u64` payload length, `u64` payload checksum.
const FORMAT_HEADER_LEN: usize = 8 + 8 + 8;
const FORMAT_CHECKSUM_SEED: u64 = 0x4654_5846_4d54_3035;

/// Upper bound for control sequence names, macros and tokens per list in a format file.
const MAX_FORMAT_ITEMS: usize = 1 << 24;
/// `FontDef` / `FontKey::tfm_id` are `u16`.
const MAX_FONT_SLOTS: usize = 1 << 16;

fn format_checksum(payload: &[u8]) -> u64 {
    let mut h = DetHasher::with_seed(FORMAT_CHECKSUM_SEED);
    h.write(payload);
    h.finish()
}

/// Test support: rewrite the payload length and checksum of a (mutated) `.rtexfmt` image so
/// that robustness tests reach the payload decoder instead of stopping at the checksum.
/// Returns `false` if `bytes` is too short to hold a header.
#[doc(hidden)]
pub fn reseal_format_bytes(bytes: &mut [u8]) -> bool {
    if bytes.len() < FORMAT_HEADER_LEN {
        return false;
    }
    let len = (bytes.len() - FORMAT_HEADER_LEN) as u64;
    let sum = format_checksum(&bytes[FORMAT_HEADER_LEN..]);
    bytes[8..16].copy_from_slice(&len.to_le_bytes());
    bytes[16..24].copy_from_slice(&sum.to_le_bytes());
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontSlotDescriptor {
    pub tfm_name: String,
    pub style: FontStyle,
    pub at_size: Scaled,
    pub skewchar: i32,
    /// `\hyphenchar` (tex.web §576: `\defaulthyphenchar` when the font is loaded).
    pub hyphenchar: i32,
    /// `\fontdimen` values in sp once one was assigned (or the array grown, §578–580);
    /// empty while the font still has its TFM parameters.
    pub params: Vec<i32>,
    /// The control sequence name the font was declared with (`font_id_text`, §1257), which
    /// `\the\font` and messages print; empty for built-in slots.
    pub id_text: String,
}

/// Complete `--ini` Format Dump (`plain.rtexfmt` / `pdflatex.rtexfmt`) capturing
/// `SymbolInterner`, `MacroArena`, `Eqtb`, loaded `\font` descriptors, and Liang `HyphenationDict`.
#[derive(Clone, Debug)]
pub struct FormatSnapshot {
    pub format_name: String,
    pub interner: SymbolInterner,
    pub macros: MacroArena,
    pub eqtb: Eqtb,
    pub font_slots: Vec<FontSlotDescriptor>,
    pub hyphenation: HyphenationDict,
}

impl FormatSnapshot {
    /// Keep only the macro definitions some control sequence is bound to, renumbered in
    /// their original order. The arena is append-only while TeX runs (checkpoints and `\let`
    /// copies share ids), so a format boot that redefines scratch macros millions of times
    /// (expl3) would otherwise dump every definition ever made. Call at group level 0.
    pub fn compact_macros(&mut self) {
        use crate::eqtb::{CsBinding, MacroId};
        let defs = self.macros.defs_slice();
        let n_cs = self.interner.names_slice().len();
        let mut remap: Vec<u32> = vec![u32::MAX; defs.len()];
        let mut live: Vec<u32> = Vec::new();
        for i in 0..n_cs {
            if let CsBinding::Macro(m) = self.eqtb.cs(CsId(i as u32)) {
                let slot = &mut remap[m.0 as usize];
                if *slot == u32::MAX {
                    *slot = 0;
                    live.push(m.0);
                }
            }
        }
        if live.len() == defs.len() {
            return;
        }
        live.sort_unstable();
        let mut arena = MacroArena::new();
        for &old in &live {
            remap[old as usize] = arena.push_shared(Arc::clone(&defs[old as usize])).0;
        }
        for i in 0..n_cs {
            let id = CsId(i as u32);
            if let CsBinding::Macro(m) = self.eqtb.cs(id) {
                self.eqtb.set_cs(id, CsBinding::Macro(MacroId(remap[m.0 as usize])), true);
            }
        }
        arena.mark_format_boundary();
        self.macros = arena;
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let est = 65536 + self.interner.len() * 24 + self.macros.len() * 128;
        let mut out = Vec::with_capacity(est);
        out.extend_from_slice(FORMAT_MAGIC);
        // Payload length and checksum, filled in once the payload is written.
        out.extend_from_slice(&[0u8; FORMAT_HEADER_LEN - 8]);
        write_str(&mut out, &self.format_name);

        // 1. SymbolInterner
        let names = self.interner.names_slice();
        write_u32(&mut out, names.len() as u32);
        for name in names {
            write_str(&mut out, name);
        }

        // 2. MacroArena
        let defs = self.macros.defs_slice();
        write_u32(&mut out, defs.len() as u32);
        for m in defs {
            write_u32(&mut out, m.name.0);
            out.push(m.param_count);
            let flags = (m.long as u8) | ((m.outer as u8) << 1) | ((m.protected as u8) << 2);
            out.push(flags);
            encode_tokens(&mut out, &m.prefix_tokens);
            write_u16(&mut out, m.param_delimiters.len() as u16);
            for d in &m.param_delimiters {
                encode_tokens(&mut out, d);
            }
            match &m.optional_default {
                Some(opt) => {
                    out.push(1);
                    encode_tokens(&mut out, opt);
                }
                None => out.push(0),
            }
            encode_tokens(&mut out, &m.body);
        }

        // 3. FontSlotDescriptors
        write_u32(&mut out, self.font_slots.len() as u32);
        for fs in &self.font_slots {
            write_str(&mut out, &fs.tfm_name);
            out.push(fs.style as u8);
            write_i32(&mut out, fs.at_size.sp());
            write_i32(&mut out, fs.skewchar);
            write_i32(&mut out, fs.hyphenchar);
            write_u32(&mut out, fs.params.len() as u32);
            for &p in &fs.params {
                write_i32(&mut out, p);
            }
            write_str(&mut out, &fs.id_text);
        }

        // 4. Eqtb sparse/dense tables
        let cs_limit = names.len();
        write_u32(&mut out, cs_limit as u32);
        for i in 0..cs_limit {
            encode_cs_binding(&mut out, *self.eqtb.cs_bindings.get(i));
        }
        for cp in 0..256 {
            out.push(*self.eqtb.catcodes.get(cp) as u8);
        }
        for idx in 0..1280 {
            write_i32(&mut out, *self.eqtb.char_codes.get(idx));
        }
        // Registers above 4095 live in slots beyond the parameters (see `eqtb::reg_slot`).
        let slots = self.eqtb.counts.capacity().max(CountReg::TOTAL_SLOTS);
        let nz_counts: Vec<(u16, i32)> = (0..slots)
            .filter_map(|idx| {
                let v = self.eqtb.count(idx);
                (v != 0).then_some((idx as u16, v))
            })
            .collect();
        write_u32(&mut out, nz_counts.len() as u32);
        for (idx, v) in nz_counts {
            write_u16(&mut out, idx);
            write_i32(&mut out, v);
        }

        // Registers above 4095 live in slots beyond the parameters (see `eqtb::reg_slot`).
        let slots = self.eqtb.dimens.capacity().max(DimenReg::TOTAL_SLOTS);
        let nz_dimens: Vec<(u16, i32)> = (0..slots)
            .filter_map(|idx| {
                let v = self.eqtb.dimen(idx).sp();
                (v != 0).then_some((idx as u16, v))
            })
            .collect();
        write_u32(&mut out, nz_dimens.len() as u32);
        for (idx, v) in nz_dimens {
            write_u16(&mut out, idx);
            write_i32(&mut out, v);
        }

        // Registers above 4095 live in slots beyond the parameters (see `eqtb::reg_slot`).
        let slots = self.eqtb.skips.capacity().max(SkipReg::TOTAL_SLOTS);
        let nz_skips: Vec<(u16, GlueSpec)> = (0..slots)
            .filter_map(|idx| {
                let g = self.eqtb.skip(idx);
                (g != GlueSpec::ZERO).then_some((idx as u16, g))
            })
            .collect();
        write_u32(&mut out, nz_skips.len() as u32);
        for (idx, g) in nz_skips {
            write_u16(&mut out, idx);
            encode_glue(&mut out, g);
        }

        // Registers above 4095 live in slots beyond the parameters (see `eqtb::reg_slot`).
        let slots = self.eqtb.muskips.capacity().max(MuskipReg::TOTAL_SLOTS);
        let nz_muskips: Vec<(u16, GlueSpec)> = (0..slots)
            .filter_map(|idx| {
                let g = self.eqtb.muskip(idx);
                (g != GlueSpec::ZERO).then_some((idx as u16, g))
            })
            .collect();
        write_u32(&mut out, nz_muskips.len() as u32);
        for (idx, g) in nz_muskips {
            write_u16(&mut out, idx);
            encode_glue(&mut out, g);
        }

        // Registers above 4095 live in slots beyond the parameters (see `eqtb::reg_slot`).
        let slots = self.eqtb.toks.capacity().max(ToksReg::TOTAL_SLOTS);
        let nz_toks: Vec<(u16, &Arc<Vec<Token>>)> = (0..slots)
            .filter_map(|idx| self.eqtb.toks(idx).map(|t| (idx as u16, t)))
            .collect();
        write_u32(&mut out, nz_toks.len() as u32);
        for (idx, t) in nz_toks {
            write_u16(&mut out, idx);
            encode_tokens(&mut out, t);
        }

        // Registers above 4095 live in slots beyond the parameters (see `eqtb::reg_slot`).
        let slots = self.eqtb.boxes.capacity().max(BoxReg::TOTAL_SLOTS);
        let nz_boxes: Vec<(u16, &Arc<BoxRegData>)> = (0..slots)
            .filter_map(|idx| self.eqtb.box_reg(idx).map(|b| (idx as u16, b)))
            .collect();
        write_u32(&mut out, nz_boxes.len() as u32);
        for (idx, b) in nz_boxes {
            write_u16(&mut out, idx);
            out.push(b.is_vbox as u8);
            write_i32(&mut out, b.width.sp());
            write_i32(&mut out, b.height.sp());
            write_i32(&mut out, b.depth.sp());
            encode_tokens(&mut out, &b.tokens);
            write_str(&mut out, &b.plain_text);
        }
        for idx in 0..48 {
            write_u16(&mut out, *self.eqtb.math_fams.get(idx));
        }
        let fk = self.eqtb.font();
        out.push(fk.style as u8);
        write_i32(&mut out, fk.size_sp.sp());
        write_u16(&mut out, fk.tfm_id);

        // 5. Hyphenation dictionary
        self.hyphenation.encode_binary(&mut out);

        let payload_len = (out.len() - FORMAT_HEADER_LEN) as u64;
        let checksum = format_checksum(&out[FORMAT_HEADER_LEN..]);
        out[8..16].copy_from_slice(&payload_len.to_le_bytes());
        out[16..24].copy_from_slice(&checksum.to_le_bytes());
        out
    }

    /// Decode a `.rtexfmt` file.
    ///
    /// The header (magic with layout version, payload length, payload checksum) is checked
    /// first, then the payload is decoded with every count bounded by the bytes that remain,
    /// and finally [`FormatSnapshot::validate`] checks every stored index. A snapshot returned
    /// by this function can therefore not make the engine index out of bounds later.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let payload = check_format_header(bytes)?;
        let mut r = ByteReader::new(payload);
        let snap = Self::decode_payload(&mut r)
            .map_err(|e| format!("corrupt .rtexfmt format file: {e}"))?;
        if !r.is_at_end() {
            return Err(format!(
                "corrupt .rtexfmt format file: {} unexpected trailing bytes",
                r.remaining()
            ));
        }
        snap.validate()
            .map_err(|e| format!("corrupt .rtexfmt format file: {e}"))?;
        Ok(snap)
    }

    /// Check that every index stored in the snapshot points at something that exists:
    /// control sequence ids in macros and token lists, macro ids and register numbers in
    /// control sequence bindings, macro parameter slots, primitive ids (non-zero), and font
    /// slot ids. Hyphenation trie edges are checked while decoding.
    pub fn validate(&self) -> Result<(), String> {
        let n_names = self.interner.len();
        let n_macros = self.macros.len();
        // `FontKey::styled` uses the style number as slot id, so the built-in style slots are
        // always addressable even when fewer slots were saved.
        let n_fonts = self.font_slots.len().max(FontStyle::COUNT);

        let check_tokens = |toks: &[Token], what: &dyn Fn() -> String| -> Result<(), String> {
            for t in toks {
                match t.kind {
                    TokenKind::ControlSeq(id) if id.0 as usize >= n_names => {
                        return Err(format!(
                            "{} refers to control sequence {} of {n_names}",
                            what(),
                            id.0
                        ));
                    }
                    TokenKind::ParamSlot(slot) if !(1..=9).contains(&slot) => {
                        return Err(format!("{} contains parameter #{slot}", what()));
                    }
                    _ => {}
                }
            }
            Ok(())
        };

        for (i, m) in self.macros.defs_slice().iter().enumerate() {
            if m.name.0 as usize >= n_names {
                return Err(format!(
                    "macro {i} is named by control sequence {} of {n_names}",
                    m.name.0
                ));
            }
            let what = || format!("macro {i}");
            check_tokens(&m.prefix_tokens, &what)?;
            for d in &m.param_delimiters {
                check_tokens(d, &what)?;
            }
            if let Some(opt) = &m.optional_default {
                check_tokens(opt, &what)?;
            }
            check_tokens(&m.body, &what)?;
        }

        for i in 0..n_names {
            let b = self.eqtb.cs(CsId(i as u32));
            let ok = match b {
                CsBinding::Undefined
                | CsBinding::LetChar(..)
                | CsBinding::CharDef(_)
                | CsBinding::MathCharDef(_) => true,
                CsBinding::Primitive(p) => p != 0,
                CsBinding::Macro(mid) => (mid.0 as usize) < n_macros,
                CsBinding::CountDef(v) => (v as usize) < CountReg::TOTAL_SLOTS,
                CsBinding::DimenDef(v) => (v as usize) < DimenReg::TOTAL_SLOTS,
                CsBinding::SkipDef(v) => (v as usize) < SkipReg::TOTAL_SLOTS,
                CsBinding::MuskipDef(v) => (v as usize) < MuskipReg::TOTAL_SLOTS,
                CsBinding::ToksDef(v) => (v as usize) < ToksReg::TOTAL_SLOTS,
                CsBinding::FontDef(v) => (v as usize) < n_fonts,
            };
            if !ok {
                return Err(format!(
                    "control sequence {:?} has a dangling binding {b:?} ({n_macros} macros, {n_fonts} font slots)",
                    self.interner.resolve(CsId(i as u32))
                ));
            }
        }

        for idx in 0..ToksReg::TOTAL_SLOTS {
            if let Some(t) = self.eqtb.toks(idx) {
                check_tokens(t, &|| format!("token register {idx}"))?;
            }
        }
        for idx in 0..BOX_REGISTERS {
            if let Some(b) = self.eqtb.box_reg(idx) {
                check_tokens(&b.tokens, &|| format!("box register {idx}"))?;
            }
        }
        for idx in 0..MATH_FAM_SLOTS {
            let f = *self.eqtb.math_fams.get(idx);
            if f as usize >= n_fonts {
                return Err(format!(
                    "math family slot {idx} selects font {f} of {n_fonts}"
                ));
            }
        }
        let cur = self.eqtb.font().tfm_id;
        if cur as usize >= n_fonts {
            return Err(format!("current font is slot {cur} of {n_fonts}"));
        }
        Ok(())
    }

    /// Check that every primitive binding names an id in `1..=max_id`. ferritex-core does not
    /// know the `PrimId` range (it is defined in ferritex-vm), so [`FormatSnapshot::validate`]
    /// only rejects id 0; the engine should call this with its largest `PrimId` after loading.
    /// An unknown id does not panic (`PrimId::from_u16` is range-checked) but silently drops
    /// the control sequence's meaning.
    pub fn validate_primitive_ids(&self, known: impl Fn(u16) -> bool) -> Result<(), String> {
        for i in 0..self.interner.len() {
            if let CsBinding::Primitive(p) = self.eqtb.cs(CsId(i as u32)) {
                if p == 0 || !known(p) {
                    return Err(format!(
                        "control sequence {:?} is bound to unknown primitive {p}",
                        self.interner.resolve(CsId(i as u32))
                    ));
                }
            }
        }
        Ok(())
    }

    fn decode_payload(r: &mut ByteReader<'_>) -> Result<Self, String> {
        let format_name = read_str(r)?;

        let raw = r.u32_le()?;
        let name_count = r.count(raw as u64, 4, MAX_FORMAT_ITEMS, "control sequence name")?;
        let mut names = Vec::with_capacity(name_count);
        for _ in 0..name_count {
            names.push(read_str(r)?.into_boxed_str());
        }
        let interner = SymbolInterner::try_from_names_vec(names)?;

        let raw = r.u32_le()?;
        // name + param count + flags + prefix length + delimiter count + default flag + body length
        let def_count = r.count(raw as u64, 17, MAX_FORMAT_ITEMS, "macro")?;
        let mut defs = Vec::with_capacity(def_count);
        for _ in 0..def_count {
            let name = CsId(r.u32_le()?);
            let param_count = r.u8()?;
            let flags = r.u8()?;
            let prefix_tokens = decode_tokens(r)?;
            let raw = r.u16_le()?;
            let delim_len = r.count(raw as u64, 4, usize::MAX, "macro parameter delimiter")?;
            let mut param_delimiters = Vec::with_capacity(delim_len);
            for _ in 0..delim_len {
                param_delimiters.push(decode_tokens(r)?);
            }
            let optional_default = match r.u8()? {
                0 => None,
                1 => Some(decode_tokens(r)?),
                other => return Err(format!("invalid optional-argument flag {other}")),
            };
            let body = decode_tokens(r)?;
            defs.push(Arc::new(MacroDef {
                name,
                param_count,
                prefix_tokens,
                param_delimiters,
                optional_default,
                long: (flags & 1) != 0,
                outer: (flags & 2) != 0,
                protected: (flags & 4) != 0,
                body,
            }));
        }
        let mut macros = MacroArena::from_defs(defs);
        macros.mark_format_boundary();

        let raw = r.u32_le()?;
        // name length + style + size + skewchar + hyphenchar + parameter count + id length
        let font_count = r.count(raw as u64, 25, MAX_FONT_SLOTS, "font slot")?;
        let mut font_slots = Vec::with_capacity(font_count);
        for _ in 0..font_count {
            let tfm_name = read_str(r)?;
            let style = decode_font_style(r)?;
            let at_size = Scaled::from_sp(r.i32_le()?);
            let skewchar = r.i32_le()?;
            let hyphenchar = r.i32_le()?;
            let raw = r.u32_le()?;
            let n = r.count(raw as u64, 4, MAX_FORMAT_ITEMS, "font parameter")?;
            let mut params = Vec::with_capacity(n);
            for _ in 0..n {
                params.push(r.i32_le()?);
            }
            let id_text = read_str(r)?;
            font_slots.push(FontSlotDescriptor {
                tfm_name,
                style,
                at_size,
                skewchar,
                hyphenchar,
                params,
                id_text,
            });
        }

        let mut eqtb = Eqtb::new();
        eqtb.cs_bindings =
            crate::cow_table::CowPageTable::new(CsBinding::Undefined, name_count.max(1024));
        eqtb.counts = crate::cow_table::CowPageTable::new(0i32, CountReg::TOTAL_SLOTS);
        eqtb.dimens = crate::cow_table::CowPageTable::new(Scaled::ZERO, DimenReg::TOTAL_SLOTS);
        eqtb.skips = crate::cow_table::CowPageTable::new(GlueSpec::ZERO, SkipReg::TOTAL_SLOTS);
        eqtb.muskips = crate::cow_table::CowPageTable::new(GlueSpec::ZERO, MuskipReg::TOTAL_SLOTS);
        eqtb.toks = crate::cow_table::CowPageTable::new(None, ToksReg::TOTAL_SLOTS);
        eqtb.boxes = crate::cow_table::CowPageTable::new(None, BoxReg::TOTAL_SLOTS);

        let cs_limit = r.u32_le()?;
        if cs_limit as usize != name_count {
            return Err(format!(
                "{cs_limit} control sequence bindings for {name_count} names"
            ));
        }
        r.count(
            cs_limit as u64,
            1,
            MAX_FORMAT_ITEMS,
            "control sequence binding",
        )?;
        for i in 0..name_count {
            let b = decode_cs_binding(r)?;
            eqtb.cs_bindings.set(i, b);
        }
        for cp in 0..256 {
            let cat = decode_catcode(r)?;
            eqtb.catcodes.set(cp, cat);
        }
        for idx in 0..CHAR_CODE_SLOTS {
            eqtb.char_codes.set(idx, r.i32_le()?);
        }
        let raw = r.u32_le()?;
        let cnt_len = r.count(raw as u64, 6, CountReg::TOTAL_SLOTS, "count register")?;
        for _ in 0..cnt_len {
            let idx = decode_reg_index(r, CountReg::TOTAL_SLOTS, "count")?;
            eqtb.counts.set(idx, r.i32_le()?);
        }
        eqtb.sync_cached_params();
        let raw = r.u32_le()?;
        let dim_len = r.count(raw as u64, 6, DimenReg::TOTAL_SLOTS, "dimen register")?;
        for _ in 0..dim_len {
            let idx = decode_reg_index(r, DimenReg::TOTAL_SLOTS, "dimen")?;
            eqtb.dimens.set(idx, Scaled::from_sp(r.i32_le()?));
        }
        let raw = r.u32_le()?;
        let skp_len = r.count(raw as u64, 16, SkipReg::TOTAL_SLOTS, "skip register")?;
        for _ in 0..skp_len {
            let idx = decode_reg_index(r, SkipReg::TOTAL_SLOTS, "skip")?;
            eqtb.skips.set(idx, decode_glue(r)?);
        }
        let raw = r.u32_le()?;
        let msk_len = r.count(raw as u64, 16, MuskipReg::TOTAL_SLOTS, "muskip register")?;
        for _ in 0..msk_len {
            let idx = decode_reg_index(r, MuskipReg::TOTAL_SLOTS, "muskip")?;
            eqtb.muskips.set(idx, decode_glue(r)?);
        }
        let raw = r.u32_le()?;
        let tok_len = r.count(raw as u64, 6, ToksReg::TOTAL_SLOTS, "token register")?;
        for _ in 0..tok_len {
            let idx = decode_reg_index(r, ToksReg::TOTAL_SLOTS, "toks")?;
            eqtb.toks.set(idx, Some(Arc::new(decode_tokens(r)?)));
        }
        let raw = r.u32_le()?;
        // index + kind + three dimensions + token count + text length
        let box_len = r.count(raw as u64, 23, BOX_REGISTERS, "box register")?;
        for _ in 0..box_len {
            let idx = decode_reg_index(r, BOX_REGISTERS, "box")?;
            let is_vbox = r.u8()? != 0;
            let width = Scaled::from_sp(r.i32_le()?);
            let height = Scaled::from_sp(r.i32_le()?);
            let depth = Scaled::from_sp(r.i32_le()?);
            let tokens = decode_tokens(r)?;
            let plain_text = read_str(r)?;
            eqtb.boxes.set(
                idx,
                Some(Arc::new(BoxRegData {
                    is_vbox,
                    width,
                    height,
                    depth,
                    tokens,
                    plain_text,
                    material: None,
                })),
            );
        }
        for idx in 0..MATH_FAM_SLOTS {
            eqtb.math_fams.set(idx, r.u16_le()?);
        }
        let style = decode_font_style(r)?;
        let size_sp = Scaled::from_sp(r.i32_le()?);
        let tfm_id = r.u16_le()?;
        eqtb.set_font(
            FontKey {
                style,
                size_sp,
                tfm_id,
                expand_permille: 0,
            },
            true,
        );

        let hyphenation = HyphenationDict::decode_from(r)?;

        Ok(Self {
            format_name,
            interner,
            macros,
            eqtb,
            font_slots,
            hyphenation,
        })
    }
}

fn encode_tokens(out: &mut Vec<u8>, tokens: &[Token]) {
    out.reserve(4 + tokens.len() * 6);
    write_u32(out, tokens.len() as u32);
    for t in tokens {
        match t.kind {
            TokenKind::ControlSeq(id) => {
                out.push(0);
                write_u32(out, id.0);
            }
            TokenKind::Char { ch, cat } => {
                out.push(1);
                write_u32(out, ch as u32);
                out.push(cat as u8);
            }
            TokenKind::ParamSlot(slot) => {
                out.push(2);
                out.push(slot);
            }
        }
    }
}

/// `\box0..4095` plus kernel scratch & `\newbox`/`\newsavebox` private slots.
const BOX_REGISTERS: usize = BoxReg::TOTAL_SLOTS;
/// `\textfont`, `\scriptfont`, `\scriptscriptfont` for 16 families.
const MATH_FAM_SLOTS: usize = 48;
/// `\mathcode`, `\delcode`, `\sfcode`, `\lccode`, `\uccode` (256 entries each).
const CHAR_CODE_SLOTS: usize = 1280;

/// Check magic, version, payload length and checksum; return the payload.
fn check_format_header(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.len() < 8 || &bytes[..6] != FORMAT_MAGIC_FAMILY {
        return Err("not a Ferritex .rtexfmt format file (bad magic)".into());
    }
    if &bytes[..8] != FORMAT_MAGIC {
        let found = String::from_utf8_lossy(&bytes[6..8]);
        return Err(format!(
            "format file has layout version {found:?} but this Ferritex build reads version \
             {FORMAT_VERSION:02}; regenerate it with `ferritex initex`"
        ));
    }
    let mut r = ByteReader::at(bytes, 8)?;
    let (payload_len, checksum) = match (r.u64_le(), r.u64_le()) {
        (Ok(l), Ok(c)) => (l, c),
        _ => return Err("truncated .rtexfmt header".into()),
    };
    if payload_len != r.remaining() as u64 {
        return Err(format!(
            "truncated or padded .rtexfmt format file: header announces {payload_len} payload \
             bytes, file has {}",
            r.remaining()
        ));
    }
    let payload = r.rest();
    let actual = format_checksum(payload);
    if actual != checksum {
        return Err(format!(
            "corrupt .rtexfmt format file: checksum {actual:016x} does not match stored \
             {checksum:016x}; regenerate it with `ferritex initex`"
        ));
    }
    Ok(payload)
}

fn decode_tokens(r: &mut ByteReader<'_>) -> Result<Vec<Token>, String> {
    let raw = r.u32_le()?;
    // The shortest token (a parameter slot) takes two bytes.
    let len = r.count(raw as u64, 2, MAX_FORMAT_ITEMS, "token")?;
    let mut out = Vec::with_capacity(len);
    let span = SourceSpan::new(FileId::BUILTIN, 0, 0, 0);
    for _ in 0..len {
        let tag = r.u8()?;
        let kind = match tag {
            0 => TokenKind::ControlSeq(CsId(r.u32_le()?)),
            1 => {
                let ch = decode_char(r)?;
                let cat = decode_catcode(r)?;
                TokenKind::Char { ch, cat }
            }
            2 => TokenKind::ParamSlot(r.u8()?),
            other => return Err(format!("invalid token tag {other}")),
        };
        out.push(Token::new(kind, span));
    }
    Ok(out)
}

fn decode_char(r: &mut ByteReader<'_>) -> Result<char, String> {
    let cp = r.u32_le()?;
    char::from_u32(cp).ok_or_else(|| format!("invalid character code {cp:#x}"))
}

fn decode_catcode(r: &mut ByteReader<'_>) -> Result<CatCode, String> {
    let v = r.u8()?;
    CatCode::from_u8(v).ok_or_else(|| format!("invalid category code {v}"))
}

fn decode_font_style(r: &mut ByteReader<'_>) -> Result<FontStyle, String> {
    let v = r.u8()?;
    FontStyle::try_from_u8(v).ok_or_else(|| format!("invalid font style {v}"))
}

fn decode_reg_index(r: &mut ByteReader<'_>, slots: usize, what: &str) -> Result<usize, String> {
    let idx = r.u16_le()? as usize;
    if idx >= slots {
        return Err(format!(
            "{what} register index {idx} out of range (< {slots})"
        ));
    }
    Ok(idx)
}

fn encode_cs_binding(out: &mut Vec<u8>, b: CsBinding) {
    match b {
        CsBinding::Undefined => out.push(0),
        CsBinding::Primitive(p) => {
            out.push(1);
            write_u16(out, p);
        }
        CsBinding::Macro(mid) => {
            out.push(2);
            write_u32(out, mid.0);
        }
        CsBinding::LetChar(ch, cat) => {
            out.push(3);
            write_u32(out, ch as u32);
            out.push(cat as u8);
        }
        CsBinding::CharDef(v) => {
            out.push(4);
            write_u16(out, v);
        }
        CsBinding::MathCharDef(v) => {
            out.push(5);
            write_u16(out, v);
        }
        CsBinding::CountDef(v) => {
            out.push(6);
            write_u16(out, v);
        }
        CsBinding::DimenDef(v) => {
            out.push(7);
            write_u16(out, v);
        }
        CsBinding::SkipDef(v) => {
            out.push(8);
            write_u16(out, v);
        }
        CsBinding::MuskipDef(v) => {
            out.push(9);
            write_u16(out, v);
        }
        CsBinding::ToksDef(v) => {
            out.push(10);
            write_u16(out, v);
        }
        CsBinding::FontDef(v) => {
            out.push(11);
            write_u16(out, v);
        }
    }
}

fn decode_cs_binding(r: &mut ByteReader<'_>) -> Result<CsBinding, String> {
    let tag = r.u8()?;
    Ok(match tag {
        0 => CsBinding::Undefined,
        1 => CsBinding::Primitive(r.u16_le()?),
        2 => CsBinding::Macro(MacroId(r.u32_le()?)),
        3 => {
            let ch = decode_char(r)?;
            let cat = decode_catcode(r)?;
            CsBinding::LetChar(ch, cat)
        }
        4 => CsBinding::CharDef(r.u16_le()?),
        5 => CsBinding::MathCharDef(r.u16_le()?),
        6 => CsBinding::CountDef(r.u16_le()?),
        7 => CsBinding::DimenDef(r.u16_le()?),
        8 => CsBinding::SkipDef(r.u16_le()?),
        9 => CsBinding::MuskipDef(r.u16_le()?),
        10 => CsBinding::ToksDef(r.u16_le()?),
        11 => CsBinding::FontDef(r.u16_le()?),
        other => return Err(format!("invalid CsBinding tag {other}")),
    })
}

fn encode_glue(out: &mut Vec<u8>, g: GlueSpec) {
    write_i32(out, g.width.sp());
    write_i32(out, g.stretch.sp());
    out.push(g.stretch_order as u8);
    write_i32(out, g.shrink.sp());
    out.push(g.shrink_order as u8);
}

fn decode_glue_order(r: &mut ByteReader<'_>) -> Result<GlueOrder, String> {
    Ok(match r.u8()? {
        0 => GlueOrder::Normal,
        1 => GlueOrder::Fil,
        2 => GlueOrder::Fill,
        3 => GlueOrder::Filll,
        other => return Err(format!("invalid glue order {other}")),
    })
}

fn decode_glue(r: &mut ByteReader<'_>) -> Result<GlueSpec, String> {
    let width = Scaled::from_sp(r.i32_le()?);
    let stretch = Scaled::from_sp(r.i32_le()?);
    let st_o = decode_glue_order(r)?;
    let shrink = Scaled::from_sp(r.i32_le()?);
    let sh_o = decode_glue_order(r)?;
    Ok(GlueSpec {
        width,
        stretch,
        stretch_order: st_o,
        shrink,
        shrink_order: sh_o,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(kind: TokenKind) -> Token {
        Token::new(kind, SourceSpan::new(FileId::BUILTIN, 0, 0, 0))
    }

    /// Small but complete snapshot touching every section of the file layout.
    fn tiny_snapshot() -> FormatSnapshot {
        let mut interner = SymbolInterner::new();
        let relax = interner.intern("relax");
        let foo = interner.intern("foo");
        let cnt = interner.intern("mycount");
        let font = interner.intern("tenrm");
        let letx = interner.intern("letx");
        let mut macros = MacroArena::new();
        let mid = macros.alloc(MacroDef {
            name: foo,
            param_count: 1,
            prefix_tokens: vec![tok(TokenKind::Char {
                ch: '.',
                cat: CatCode::Other,
            })],
            param_delimiters: vec![vec![tok(TokenKind::ControlSeq(relax))]],
            optional_default: Some(vec![tok(TokenKind::Char {
                ch: 'd',
                cat: CatCode::Letter,
            })]),
            long: true,
            outer: false,
            protected: true,
            body: vec![
                tok(TokenKind::ControlSeq(relax)),
                tok(TokenKind::ParamSlot(1)),
                tok(TokenKind::Char {
                    ch: '\u{e9}',
                    cat: CatCode::Letter,
                }),
            ],
        });
        let mut eqtb = Eqtb::new();
        eqtb.set_cs(relax, CsBinding::Primitive(1), true);
        eqtb.set_cs(foo, CsBinding::Macro(mid), true);
        eqtb.set_cs(cnt, CsBinding::CountDef(42), true);
        eqtb.set_cs(font, CsBinding::FontDef(8), true);
        eqtb.set_cs(letx, CsBinding::LetChar('x', CatCode::Letter), true);
        eqtb.set_count(42, 7, true);
        eqtb.set_dimen(DimenReg::HSIZE, Scaled::from_pt_int(300), true);
        eqtb.set_skip(SkipReg::PARSKIP, GlueSpec::hfil(), true);
        eqtb.set_muskip(
            MuskipReg::THIN_MUSKIP,
            GlueSpec::fixed(Scaled::ONE_PT),
            true,
        );
        eqtb.set_toks(
            ToksReg::EVERY_PAR,
            Some(Arc::new(vec![tok(TokenKind::ControlSeq(relax))])),
            true,
        );
        eqtb.set_box_reg(
            3,
            Some(Arc::new(BoxRegData {
                is_vbox: true,
                width: Scaled::ONE_PT,
                height: Scaled::ONE_PT,
                depth: Scaled::ZERO,
                tokens: vec![tok(TokenKind::ControlSeq(foo))],
                plain_text: "box".into(),
                material: None,
            })),
            true,
        );
        eqtb.set_math_fam_font(0, 1, 8, true);
        let mut hyphenation = HyphenationDict::new();
        for p in [
            "hy3ph", "2p1h", "ph2e", "hen5a", "2n1a", "1tio", "2io", "o2n",
        ] {
            hyphenation.insert_pattern(p);
        }
        hyphenation.insert_exception("ta-ble");
        let mut font_slots = Vec::new();
        for i in 0..9u8 {
            font_slots.push(FontSlotDescriptor {
                tfm_name: format!("cmr{i}"),
                style: FontStyle::from_u8(i % 8),
                at_size: Scaled::from_pt_int(10),
                skewchar: -1,
                hyphenchar: 45,
                params: Vec::new(),
                id_text: String::new(),
            });
        }
        FormatSnapshot {
            format_name: "tiny".into(),
            interner,
            macros,
            eqtb,
            font_slots,
            hyphenation,
        }
    }

    fn sealed(payload: &[u8]) -> Vec<u8> {
        let mut out = FORMAT_MAGIC.to_vec();
        out.extend_from_slice(&[0u8; FORMAT_HEADER_LEN - 8]);
        out.extend_from_slice(payload);
        assert!(reseal_format_bytes(&mut out));
        out
    }

    fn load_err(bytes: &[u8]) -> String {
        match FormatSnapshot::from_bytes(bytes) {
            Ok(_) => panic!("corrupt format was accepted"),
            Err(e) => e,
        }
    }

    #[test]
    fn tiny_snapshot_round_trips() {
        let snap = tiny_snapshot();
        snap.validate().expect("tiny snapshot is valid");
        let bytes = snap.to_bytes();
        let back = FormatSnapshot::from_bytes(&bytes).expect("reload");
        assert_eq!(back.to_bytes(), bytes);
        assert_eq!(back.interner.len(), 5);
        assert_eq!(back.macros.len(), 1);
        assert_eq!(back.eqtb.count(42), 7);
        assert_eq!(back.hyphenation.hyphenate("table", 2, 3), vec![2]);
    }

    #[test]
    fn header_version_length_and_checksum_are_enforced() {
        let bytes = tiny_snapshot().to_bytes();
        assert!(load_err(b"").contains("bad magic"));
        assert!(load_err(b"PK\x03\x04garbage").contains("bad magic"));
        let mut old = bytes.clone();
        old[..8].copy_from_slice(b"FTXFMT03");
        let e = load_err(&old);
        assert!(e.contains("\"03\"") && e.contains("regenerate"), "{e}");
        assert!(load_err(&bytes[..20]).contains("header"));
        assert!(load_err(&bytes[..bytes.len() - 1]).contains("truncated"));
        let mut padded = bytes.clone();
        padded.push(0);
        assert!(load_err(&padded).contains("truncated or padded"));
        let mut flipped = bytes.clone();
        let mid = FORMAT_HEADER_LEN + (bytes.len() - FORMAT_HEADER_LEN) / 2;
        flipped[mid] ^= 0x10;
        assert!(load_err(&flipped).contains("checksum"));
    }

    // Reviewer reproducer `evil_count.rtexfmt`: a 17-byte file whose name count asked for a
    // 64 GiB allocation and aborted the process. Here with a valid header and checksum, so the
    // payload decoder itself has to refuse the count.
    #[test]
    fn huge_counts_are_refused_before_allocating() {
        let mut p = Vec::new();
        write_str(&mut p, "x");
        write_u32(&mut p, 0xffff_fff0);
        let e = load_err(&sealed(&p));
        assert!(e.contains("implausible control sequence name count"), "{e}");

        // `evil_strlen.rtexfmt`: a string length of almost 4 GiB (wrapped `cur + len` on wasm32).
        let mut p = Vec::new();
        write_str(&mut p, "x");
        write_u32(&mut p, 1);
        write_u32(&mut p, 0xffff_fff0);
        let e = load_err(&sealed(&p));
        assert!(e.contains("unexpected end of data"), "{e}");

        // Every 4-byte window of a real file, one at a time, replaced by a huge value.
        let good = tiny_snapshot().to_bytes();
        let payload = &good[FORMAT_HEADER_LEN..];
        for off in 0..payload.len().saturating_sub(4) {
            let mut p = payload.to_vec();
            p[off..off + 4].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
            let _ = FormatSnapshot::from_bytes(&sealed(&p));
        }
    }

    #[test]
    fn reviewer_reproducer_files_are_refused() {
        // Version-3 files from the review: refused by the version check before any decoding.
        let evil_count = include_bytes!("../tests/data/evil_count.rtexfmt");
        let evil_strlen = include_bytes!("../tests/data/evil_strlen.rtexfmt");
        for bytes in [&evil_count[..], &evil_strlen[..]] {
            assert!(load_err(bytes).contains("regenerate"));
        }
        // The same bytes relabelled as the current version stop at the header checks.
        let mut v = evil_count.to_vec();
        v[..8].copy_from_slice(FORMAT_MAGIC);
        assert!(load_err(&v).contains("header"));
    }

    fn with_tiny<F: FnOnce(&mut FormatSnapshot)>(f: F) -> String {
        let mut snap = tiny_snapshot();
        f(&mut snap);
        load_err(&snap.to_bytes())
    }

    fn with_tiny_macro<F: FnOnce(&mut MacroDef)>(f: F) -> String {
        with_tiny(|s| {
            let mut d = s.macros.defs_slice()[0].as_ref().clone();
            f(&mut d);
            s.macros = MacroArena::from_defs(vec![Arc::new(d)]);
        })
    }

    // Reviewer reproducers `dangling_*.rtexfmt`: indices that used to load and then panicked
    // (macro id at eqtb.rs:147) or silently changed the output.
    #[test]
    fn dangling_indices_are_refused() {
        let foo = CsId(1);
        let e = with_tiny(|s| {
            s.eqtb
                .set_cs(foo, CsBinding::Macro(MacroId(9_999_999)), true)
        });
        assert!(e.contains("dangling binding Macro"), "{e}");

        let e = with_tiny_macro(|d| d.body.push(tok(TokenKind::ControlSeq(CsId(777)))));
        assert!(e.contains("control sequence 777"), "{e}");
        for slot in [0u8, 10, 200] {
            let e = with_tiny_macro(|d| d.body.push(tok(TokenKind::ParamSlot(slot))));
            assert!(e.contains(&format!("parameter #{slot}")), "{e}");
        }
        let e = with_tiny_macro(|d| d.name = CsId(4000));
        assert!(e.contains("named by control sequence 4000"), "{e}");

        let e = with_tiny(|s| s.eqtb.set_cs(foo, CsBinding::Primitive(0), true));
        assert!(e.contains("Primitive(0)"), "{e}");
        let mut s = tiny_snapshot();
        s.eqtb.set_cs(foo, CsBinding::Primitive(713), true);
        let s = FormatSnapshot::from_bytes(&s.to_bytes()).expect("core cannot judge 713");
        assert!(s.validate_primitive_ids(|p| p <= 713).is_ok());
        let e = s.validate_primitive_ids(|p| p <= 700).unwrap_err();
        assert!(e.contains("unknown primitive 713"), "{e}");
        let e = with_tiny(|s| s.eqtb.set_cs(foo, CsBinding::FontDef(500), true));
        assert!(e.contains("FontDef(500)"), "{e}");
        let e = with_tiny(|s| s.eqtb.set_cs(foo, CsBinding::CountDef(60_000), true));
        assert!(e.contains("CountDef(60000)"), "{e}");
        let e = with_tiny(|s| s.eqtb.set_cs(foo, CsBinding::ToksDef(5_000), true));
        assert!(e.contains("ToksDef(5000)"), "{e}");
        let e = with_tiny(|s| {
            let mut fk = s.eqtb.font();
            fk.tfm_id = 300;
            s.eqtb.set_font(fk, true);
        });
        assert!(e.contains("current font is slot 300"), "{e}");
        let e = with_tiny(|s| s.eqtb.set_math_fam_font(2, 15, 900, true));
        assert!(e.contains("selects font 900"), "{e}");
        let e = with_tiny(|s| {
            let bad = vec![tok(TokenKind::ControlSeq(CsId(5)))];
            s.eqtb.set_toks(12, Some(Arc::new(bad)), true)
        });
        assert!(e.contains("token register 12"), "{e}");
        let e = with_tiny(|s| {
            let mut names = s.interner.names_slice().to_vec();
            names.push(names[0].clone());
            s.interner = SymbolInterner::from_names_vec(names);
        });
        assert!(e.contains("occurs twice"), "{e}");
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
            if n == 0 {
                0
            } else {
                (self.next() % n as u64) as usize
            }
        }
    }

    /// Deterministic truncations, bit flips and 4-byte overwrites of the payload. Unsealed, the
    /// checksum must catch every one; resealed, they reach the decoder, and every outcome must
    /// be `Ok` or `Err`, never a panic. Accepted snapshots must survive re-encoding and use.
    #[test]
    fn mutated_formats_never_panic() {
        let good = tiny_snapshot().to_bytes();
        let mut rng = Rng(0x5eed_f00d_d00d_beef);
        let mut accepted = 0usize;
        for iter in 0..2_000 {
            let mut v = good.clone();
            let payload_len = v.len() - FORMAT_HEADER_LEN;
            match iter % 4 {
                0 => v.truncate(FORMAT_HEADER_LEN + rng.below(payload_len)),
                1 | 2 => {
                    for _ in 0..1 + rng.below(3) {
                        let p = FORMAT_HEADER_LEN + rng.below(payload_len);
                        v[p] ^= 1 << rng.below(8);
                    }
                }
                _ => {
                    let p = FORMAT_HEADER_LEN + rng.below(payload_len - 4);
                    let pats = [[0xff; 4], [0xf0, 0xff, 0xff, 0x7f], [0, 0, 0, 0x80]];
                    v[p..p + 4].copy_from_slice(&pats[rng.below(3)]);
                }
            }
            if v != good {
                assert!(FormatSnapshot::from_bytes(&v).is_err(), "iter {iter}");
            }
            reseal_format_bytes(&mut v);
            if let Ok(s) = FormatSnapshot::from_bytes(&v) {
                accepted += 1;
                let again = s.to_bytes();
                FormatSnapshot::from_bytes(&again).expect("re-encoded snapshot reloads");
                let _ = s.hyphenation.hyphenate("hyphenation", 2, 3);
                let _ = s.hyphenation.hyphenate("table", 0, usize::MAX);
                for i in 0..s.interner.len() {
                    if let CsBinding::Macro(m) = s.eqtb.cs(CsId(i as u32)) {
                        let _ = s.macros.get(m);
                    }
                }
            }
        }
        // Flips inside character data or register values are legitimately accepted.
        assert!(accepted > 0 && accepted < 2_000, "accepted {accepted}");
    }
}

