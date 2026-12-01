use std::sync::Arc;

use crate::eqtb::{
    BoxRegData, CatCode, CountReg, CsBinding, DimenReg, Eqtb, FontKey, FontStyle, MacroArena,
    MacroDef, MacroId, MuskipReg, SkipReg, Token, TokenKind, ToksReg,
};
use crate::hyphen::{
    read_i32, read_str, read_u16, read_u32, read_u8, write_i32, write_str, write_u16, write_u32,
    HyphenationDict,
};
use crate::interner::{CsId, SymbolInterner};
use crate::scaled::{GlueOrder, GlueSpec, Scaled};
use crate::span::{FileId, SourceSpan};

const FORMAT_MAGIC: &[u8; 8] = b"FTXFMT03";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontSlotDescriptor {
    pub tfm_name: String,
    pub style: FontStyle,
    pub at_size: Scaled,
    pub skewchar: i32,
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
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(65536);
        out.extend_from_slice(FORMAT_MAGIC);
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
        let nz_counts: Vec<(u16, i32)> = (0..CountReg::TOTAL_SLOTS)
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

        let nz_dimens: Vec<(u16, i32)> = (0..DimenReg::TOTAL_SLOTS)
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

        let nz_skips: Vec<(u16, GlueSpec)> = (0..SkipReg::TOTAL_SLOTS)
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

        let nz_muskips: Vec<(u16, GlueSpec)> = (0..MuskipReg::TOTAL_SLOTS)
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

        let nz_toks: Vec<(u16, &Arc<Vec<Token>>)> = (0..ToksReg::TOTAL_SLOTS)
            .filter_map(|idx| self.eqtb.toks(idx).map(|t| (idx as u16, t)))
            .collect();
        write_u32(&mut out, nz_toks.len() as u32);
        for (idx, t) in nz_toks {
            write_u16(&mut out, idx);
            encode_tokens(&mut out, t);
        }

        let nz_boxes: Vec<(u16, &Arc<BoxRegData>)> = (0..4096)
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
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 8 || &bytes[..8] != FORMAT_MAGIC {
            return Err("invalid .rtexfmt magic header".into());
        }
        let mut cur = 8usize;
        let format_name = read_str(bytes, &mut cur)?;

        let name_count = read_u32(bytes, &mut cur)? as usize;
        let mut names = Vec::with_capacity(name_count);
        for _ in 0..name_count {
            names.push(read_str(bytes, &mut cur)?.into_boxed_str());
        }
        let interner = SymbolInterner::from_names_vec(names);

        let def_count = read_u32(bytes, &mut cur)? as usize;
        let mut defs = Vec::with_capacity(def_count);
        for _ in 0..def_count {
            let name = CsId(read_u32(bytes, &mut cur)?);
            let param_count = read_u8(bytes, &mut cur)?;
            let flags = read_u8(bytes, &mut cur)?;
            let prefix_tokens = decode_tokens(bytes, &mut cur)?;
            let delim_len = read_u16(bytes, &mut cur)? as usize;
            let mut param_delimiters = Vec::with_capacity(delim_len);
            for _ in 0..delim_len {
                param_delimiters.push(decode_tokens(bytes, &mut cur)?);
            }
            let optional_default = if read_u8(bytes, &mut cur)? != 0 {
                Some(decode_tokens(bytes, &mut cur)?)
            } else {
                None
            };
            let body = decode_tokens(bytes, &mut cur)?;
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
        let macros = MacroArena::from_defs(defs);

        let font_count = read_u32(bytes, &mut cur)? as usize;
        let mut font_slots = Vec::with_capacity(font_count);
        for _ in 0..font_count {
            let tfm_name = read_str(bytes, &mut cur)?;
            let style = FontStyle::from_u8(read_u8(bytes, &mut cur)?);
            let at_size = Scaled::from_sp(read_i32(bytes, &mut cur)?);
            let skewchar = read_i32(bytes, &mut cur)?;
            font_slots.push(FontSlotDescriptor {
                tfm_name,
                style,
                at_size,
                skewchar,
            });
        }

        let mut eqtb = Eqtb::new();
        eqtb.counts = crate::cow_table::CowPageTable::new(0i32, CountReg::TOTAL_SLOTS);
        eqtb.dimens = crate::cow_table::CowPageTable::new(Scaled::ZERO, DimenReg::TOTAL_SLOTS);
        eqtb.skips = crate::cow_table::CowPageTable::new(GlueSpec::ZERO, SkipReg::TOTAL_SLOTS);
        eqtb.muskips = crate::cow_table::CowPageTable::new(GlueSpec::ZERO, MuskipReg::TOTAL_SLOTS);

        let cs_limit = read_u32(bytes, &mut cur)? as usize;
        for i in 0..cs_limit {
            let b = decode_cs_binding(bytes, &mut cur)?;
            eqtb.cs_bindings.set(i, b);
        }
        for cp in 0..256 {
            let cat = CatCode::from_u8(read_u8(bytes, &mut cur)?).unwrap_or(CatCode::Other);
            eqtb.catcodes.set(cp, cat);
        }
        for idx in 0..1280 {
            eqtb.char_codes.set(idx, read_i32(bytes, &mut cur)?);
        }
        let cnt_len = read_u32(bytes, &mut cur)? as usize;
        for _ in 0..cnt_len {
            let idx = read_u16(bytes, &mut cur)? as usize;
            eqtb.counts.set(idx, read_i32(bytes, &mut cur)?);
        }
        let dim_len = read_u32(bytes, &mut cur)? as usize;
        for _ in 0..dim_len {
            let idx = read_u16(bytes, &mut cur)? as usize;
            eqtb.dimens
                .set(idx, Scaled::from_sp(read_i32(bytes, &mut cur)?));
        }
        let skp_len = read_u32(bytes, &mut cur)? as usize;
        for _ in 0..skp_len {
            let idx = read_u16(bytes, &mut cur)? as usize;
            eqtb.skips.set(idx, decode_glue(bytes, &mut cur)?);
        }
        let msk_len = read_u32(bytes, &mut cur)? as usize;
        for _ in 0..msk_len {
            let idx = read_u16(bytes, &mut cur)? as usize;
            eqtb.muskips.set(idx, decode_glue(bytes, &mut cur)?);
        }
        let tok_len = read_u32(bytes, &mut cur)? as usize;
        for _ in 0..tok_len {
            let idx = read_u16(bytes, &mut cur)? as usize;
            eqtb.toks
                .set(idx, Some(Arc::new(decode_tokens(bytes, &mut cur)?)));
        }
        let box_len = read_u32(bytes, &mut cur)? as usize;
        for _ in 0..box_len {
            let idx = read_u16(bytes, &mut cur)? as usize;
            let is_vbox = read_u8(bytes, &mut cur)? != 0;
            let width = Scaled::from_sp(read_i32(bytes, &mut cur)?);
            let height = Scaled::from_sp(read_i32(bytes, &mut cur)?);
            let depth = Scaled::from_sp(read_i32(bytes, &mut cur)?);
            let tokens = decode_tokens(bytes, &mut cur)?;
            let plain_text = read_str(bytes, &mut cur)?;
            eqtb.boxes.set(
                idx,
                Some(Arc::new(BoxRegData {
                    is_vbox,
                    width,
                    height,
                    depth,
                    tokens,
                    plain_text,
                })),
            );
        }
        for idx in 0..48 {
            eqtb.math_fams.set(idx, read_u16(bytes, &mut cur)?);
        }
        let style = FontStyle::from_u8(read_u8(bytes, &mut cur)?);
        let size_sp = Scaled::from_sp(read_i32(bytes, &mut cur)?);
        let tfm_id = read_u16(bytes, &mut cur)?;
        eqtb.set_font(
            FontKey {
                style,
                size_sp,
                tfm_id,
                expand_permille: 0,
            },
            true,
        );

        let hyphenation = HyphenationDict::decode_binary(bytes, &mut cur)?;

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

fn decode_tokens(bytes: &[u8], cur: &mut usize) -> Result<Vec<Token>, String> {
    let len = read_u32(bytes, cur)? as usize;
    let mut out = Vec::with_capacity(len);
    let span = SourceSpan::new(FileId::BUILTIN, 0, 0, 0);
    for _ in 0..len {
        let tag = read_u8(bytes, cur)?;
        let kind = match tag {
            0 => TokenKind::ControlSeq(CsId(read_u32(bytes, cur)?)),
            1 => {
                let cp = read_u32(bytes, cur)?;
                let ch = char::from_u32(cp).unwrap_or(char::REPLACEMENT_CHARACTER);
                let cat = CatCode::from_u8(read_u8(bytes, cur)?).unwrap_or(CatCode::Other);
                TokenKind::Char { ch, cat }
            }
            2 => TokenKind::ParamSlot(read_u8(bytes, cur)?),
            other => return Err(format!("invalid token tag {other}")),
        };
        out.push(Token::new(kind, span));
    }
    Ok(out)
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

fn decode_cs_binding(bytes: &[u8], cur: &mut usize) -> Result<CsBinding, String> {
    let tag = read_u8(bytes, cur)?;
    Ok(match tag {
        0 => CsBinding::Undefined,
        1 => CsBinding::Primitive(read_u16(bytes, cur)?),
        2 => CsBinding::Macro(MacroId(read_u32(bytes, cur)?)),
        3 => {
            let ch = char::from_u32(read_u32(bytes, cur)?).unwrap_or('?');
            let cat = CatCode::from_u8(read_u8(bytes, cur)?).unwrap_or(CatCode::Other);
            CsBinding::LetChar(ch, cat)
        }
        4 => CsBinding::CharDef(read_u16(bytes, cur)?),
        5 => CsBinding::MathCharDef(read_u16(bytes, cur)?),
        6 => CsBinding::CountDef(read_u16(bytes, cur)?),
        7 => CsBinding::DimenDef(read_u16(bytes, cur)?),
        8 => CsBinding::SkipDef(read_u16(bytes, cur)?),
        9 => CsBinding::MuskipDef(read_u16(bytes, cur)?),
        10 => CsBinding::ToksDef(read_u16(bytes, cur)?),
        11 => CsBinding::FontDef(read_u16(bytes, cur)?),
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

fn decode_glue(bytes: &[u8], cur: &mut usize) -> Result<GlueSpec, String> {
    let width = Scaled::from_sp(read_i32(bytes, cur)?);
    let stretch = Scaled::from_sp(read_i32(bytes, cur)?);
    let st_o = match read_u8(bytes, cur)? {
        1 => GlueOrder::Fil,
        2 => GlueOrder::Fill,
        3 => GlueOrder::Filll,
        _ => GlueOrder::Normal,
    };
    let shrink = Scaled::from_sp(read_i32(bytes, cur)?);
    let sh_o = match read_u8(bytes, cur)? {
        1 => GlueOrder::Fil,
        2 => GlueOrder::Fill,
        3 => GlueOrder::Filll,
        _ => GlueOrder::Normal,
    };
    Ok(GlueSpec {
        width,
        stretch,
        stretch_order: st_o,
        shrink,
        shrink_order: sh_o,
    })
}
