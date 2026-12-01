use std::collections::HashMap;

use ferritex_core::Scaled;

#[derive(Clone, Debug)]
pub struct VfSubfont {
    pub id: u32,
    pub tfm_name: String,
    pub scale_fix: i32,
    pub design_fix: i32,
}

#[derive(Clone, Debug)]
pub struct VfCharPacket {
    pub tfm_width_fix: i32,
    pub dvi_program: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VfOp {
    Glyph {
        subfont_tfm: String,
        at_size: Scaled,
        char_code: u8,
        dx: Scaled,
        dy: Scaled,
    },
    Rule {
        dx: Scaled,
        dy: Scaled,
        width: Scaled,
        height: Scaled,
    },
}

/// Knuth `.vf` (Virtual Font) parser & mini-DVI packet interpreter (`VFtoVP` spec).
/// Unlocks PostScript/Type1 re-encoded fonts (`times` / `ptmr7t.vf` -> `ptmr8r`),
/// `newtx`, `mathptmx`, composite accented glyphs, and fake ligatures on arXiv!
#[derive(Clone, Debug)]
pub struct VirtualFont {
    pub name: String,
    pub checksum: u32,
    pub design_size_fix: i32,
    pub default_subfont: Option<u32>,
    pub subfonts: HashMap<u32, VfSubfont>,
    pub packets: HashMap<u32, VfCharPacket>,
}

impl VirtualFont {
    pub fn parse(name: impl Into<String>, bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() < 12 || bytes[0] != 247 || bytes[1] != 202 {
            return Err("invalid .vf preamble header (expected 247, 202)");
        }
        let comment_len = bytes[2] as usize;
        let mut pos = 3 + comment_len;
        if pos + 8 > bytes.len() {
            return Err("truncated .vf header");
        }
        let checksum = read_u32_be(bytes, &mut pos)?;
        let design_size_fix = read_i32_be(bytes, &mut pos)?;

        let mut subfonts = HashMap::new();
        let mut default_subfont = None;
        let mut packets = HashMap::new();

        while pos < bytes.len() {
            let cmd = bytes[pos];
            pos += 1;
            match cmd {
                248 => break, // POST
                243..=246 => {
                    // FNT_DEF1..4
                    let k_bytes = (cmd - 242) as usize;
                    let font_num = read_uint_be(bytes, &mut pos, k_bytes)?;
                    let _cs = read_u32_be(bytes, &mut pos)?;
                    let scale_fix = read_i32_be(bytes, &mut pos)?;
                    let design_fix = read_i32_be(bytes, &mut pos)?;
                    if pos + 2 > bytes.len() {
                        return Err("truncated FNT_DEF path");
                    }
                    let area_len = bytes[pos] as usize;
                    let name_len = bytes[pos + 1] as usize;
                    pos += 2;
                    if pos + area_len + name_len > bytes.len() {
                        return Err("truncated FNT_DEF font name");
                    }
                    let raw_name = &bytes[pos + area_len..pos + area_len + name_len];
                    pos += area_len + name_len;
                    let tfm_name = String::from_utf8_lossy(raw_name).into_owned();
                    if default_subfont.is_none() {
                        default_subfont = Some(font_num);
                    }
                    subfonts.insert(
                        font_num,
                        VfSubfont {
                            id: font_num,
                            tfm_name,
                            scale_fix,
                            design_fix,
                        },
                    );
                }
                242 => {
                    // Long packet (`pl[4], cc[4], tfm[4], dvi[pl]`)
                    let pl = read_u32_be(bytes, &mut pos)? as usize;
                    let cc = read_u32_be(bytes, &mut pos)?;
                    let tfm_w = read_i32_be(bytes, &mut pos)?;
                    if pos + pl > bytes.len() {
                        return Err("truncated long .vf packet");
                    }
                    let dvi = bytes[pos..pos + pl].to_vec();
                    pos += pl;
                    packets.insert(
                        cc,
                        VfCharPacket {
                            tfm_width_fix: tfm_w,
                            dvi_program: dvi,
                        },
                    );
                }
                pl_byte if pl_byte < 242 => {
                    let pl = pl_byte as usize;
                    if pos + 4 + pl > bytes.len() {
                        return Err("truncated short .vf packet");
                    }
                    let cc = bytes[pos] as u32;
                    pos += 1;
                    let tfm_w = ((bytes[pos] as i32) << 16)
                        | ((bytes[pos + 1] as i32) << 8)
                        | (bytes[pos + 2] as i32);
                    pos += 3;
                    let dvi = bytes[pos..pos + pl].to_vec();
                    pos += pl;
                    packets.insert(
                        cc,
                        VfCharPacket {
                            tfm_width_fix: tfm_w,
                            dvi_program: dvi,
                        },
                    );
                }
                _ => return Err("unexpected opcode in .vf top level"),
            }
        }

        Ok(Self {
            name: name.into(),
            checksum,
            design_size_fix,
            default_subfont,
            subfonts,
            packets,
        })
    }

    /// Execute the mini-DVI subroutine for `char_code` at `at_size`, returning resolved
    /// subfont glyphs and rules with exact `Scaled` (`sp`) offsets.
    pub fn expand_char<F>(
        &self,
        char_code: u8,
        at_size: Scaled,
        mut subfont_char_width: F,
    ) -> Option<Vec<VfOp>>
    where
        F: FnMut(&str, Scaled, u8) -> Scaled,
    {
        let pkt = self.packets.get(&(char_code as u32))?;
        let dvi = &pkt.dvi_program;
        let mut pos = 0usize;

        let mut cur_fnt = self.default_subfont?;
        let (mut h, mut v, mut w, mut x, mut y, mut z) = (
            Scaled::ZERO,
            Scaled::ZERO,
            Scaled::ZERO,
            Scaled::ZERO,
            Scaled::ZERO,
            Scaled::ZERO,
        );
        let mut stack: Vec<(Scaled, Scaled, Scaled, Scaled, Scaled, Scaled)> = Vec::new();
        let mut ops = Vec::with_capacity(2);

        let scale_fix = |fix: i32| -> Scaled { Scaled::from_tfm_fix_word(fix, at_size) };

        while pos < dvi.len() {
            let op = dvi[pos];
            pos += 1;
            match op {
                0..=127 => {
                    if let Some(sf) = self.subfonts.get(&cur_fnt) {
                        let sf_size = Scaled::from_tfm_fix_word(sf.scale_fix, at_size);
                        let adv = subfont_char_width(&sf.tfm_name, sf_size, op);
                        ops.push(VfOp::Glyph {
                            subfont_tfm: sf.tfm_name.clone(),
                            at_size: sf_size,
                            char_code: op,
                            dx: h,
                            dy: v,
                        });
                        h += adv;
                    }
                }
                128..=131 | 133..=136 => {
                    let is_put = op >= 133;
                    let k = (if is_put { op - 132 } else { op - 127 }) as usize;
                    let Ok(c) = read_uint_be(dvi, &mut pos, k) else {
                        break;
                    };
                    if let Some(sf) = self.subfonts.get(&cur_fnt) {
                        let sf_size = Scaled::from_tfm_fix_word(sf.scale_fix, at_size);
                        let ch_u8 = (c & 0xff) as u8;
                        let adv = subfont_char_width(&sf.tfm_name, sf_size, ch_u8);
                        ops.push(VfOp::Glyph {
                            subfont_tfm: sf.tfm_name.clone(),
                            at_size: sf_size,
                            char_code: ch_u8,
                            dx: h,
                            dy: v,
                        });
                        if !is_put {
                            h += adv;
                        }
                    }
                }
                132 | 137 => {
                    // SET_RULE / PUT_RULE
                    let Ok(a) = read_i32_be(dvi, &mut pos) else {
                        break;
                    };
                    let Ok(b) = read_i32_be(dvi, &mut pos) else {
                        break;
                    };
                    let rw = scale_fix(b);
                    let rh = scale_fix(a);
                    if rw.sp() > 0 && rh.sp() > 0 {
                        ops.push(VfOp::Rule {
                            dx: h,
                            dy: v - rh,
                            width: rw,
                            height: rh,
                        });
                    }
                    if op == 132 {
                        h += rw;
                    }
                }
                138 => {} // NOP
                141 => stack.push((h, v, w, x, y, z)),
                142 => {
                    if let Some(s) = stack.pop() {
                        (h, v, w, x, y, z) = s;
                    }
                }
                143..=146 => {
                    let k = (op - 142) as usize;
                    if let Ok(d) = read_sint_be(dvi, &mut pos, k) {
                        h += scale_fix(d);
                    }
                }
                147 => h += w,
                148..=151 => {
                    let k = (op - 147) as usize;
                    if let Ok(d) = read_sint_be(dvi, &mut pos, k) {
                        w = scale_fix(d);
                        h += w;
                    }
                }
                152 => h += x,
                153..=156 => {
                    let k = (op - 152) as usize;
                    if let Ok(d) = read_sint_be(dvi, &mut pos, k) {
                        x = scale_fix(d);
                        h += x;
                    }
                }
                157..=160 => {
                    let k = (op - 156) as usize;
                    if let Ok(d) = read_sint_be(dvi, &mut pos, k) {
                        v += scale_fix(d);
                    }
                }
                161 => v += y,
                162..=165 => {
                    let k = (op - 161) as usize;
                    if let Ok(d) = read_sint_be(dvi, &mut pos, k) {
                        y = scale_fix(d);
                        v += y;
                    }
                }
                166 => v += z,
                167..=170 => {
                    let k = (op - 166) as usize;
                    if let Ok(d) = read_sint_be(dvi, &mut pos, k) {
                        z = scale_fix(d);
                        v += z;
                    }
                }
                171..=234 => cur_fnt = (op - 171) as u32,
                235..=238 => {
                    let k = (op - 234) as usize;
                    if let Ok(f) = read_uint_be(dvi, &mut pos, k) {
                        cur_fnt = f;
                    }
                }
                239..=242 => {
                    let k = (op - 238) as usize;
                    if let Ok(slen) = read_uint_be(dvi, &mut pos, k) {
                        pos = (pos + slen as usize).min(dvi.len());
                    }
                }
                _ => break,
            }
        }

        Some(ops)
    }
}

fn read_u32_be(bytes: &[u8], pos: &mut usize) -> Result<u32, &'static str> {
    if *pos + 4 > bytes.len() {
        return Err("EOF reading u32");
    }
    let v = u32::from_be_bytes([
        bytes[*pos],
        bytes[*pos + 1],
        bytes[*pos + 2],
        bytes[*pos + 3],
    ]);
    *pos += 4;
    Ok(v)
}

fn read_i32_be(bytes: &[u8], pos: &mut usize) -> Result<i32, &'static str> {
    Ok(read_u32_be(bytes, pos)? as i32)
}

fn read_uint_be(bytes: &[u8], pos: &mut usize, k: usize) -> Result<u32, &'static str> {
    if *pos + k > bytes.len() {
        return Err("EOF reading uint");
    }
    let mut v = 0u32;
    for i in 0..k {
        v = (v << 8) | (bytes[*pos + i] as u32);
    }
    *pos += k;
    Ok(v)
}

fn read_sint_be(bytes: &[u8], pos: &mut usize, k: usize) -> Result<i32, &'static str> {
    if *pos + k > bytes.len() || k == 0 {
        return Err("EOF reading sint");
    }
    let mut v = (bytes[*pos] as i8) as i32;
    for i in 1..k {
        v = (v << 8) | (bytes[*pos + i] as i32);
    }
    *pos += k;
    Ok(v)
}
