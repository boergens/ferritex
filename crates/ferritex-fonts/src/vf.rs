use std::collections::HashMap;

use ferritex_core::bytes::{ByteReader, ReadError};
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
    /// Parse a `.vf` file (preamble, font definitions, character packets, postamble).
    /// Every length is bounds-checked, so a corrupt file yields `Err` rather than a panic.
    pub fn parse(name: impl Into<String>, bytes: &[u8]) -> Result<Self, String> {
        let mut r = ByteReader::new(bytes);
        Self::parse_from(name.into(), &mut r).map_err(|e| format!("{e} (at byte {})", r.position()))
    }

    fn parse_from(name: String, r: &mut ByteReader<'_>) -> Result<Self, String> {
        if r.u8()? != 247 || r.u8()? != 202 {
            return Err("invalid .vf preamble (expected 247, 202)".into());
        }
        let comment_len = r.u8()? as usize;
        r.skip(comment_len)?;
        let checksum = r.u32_be()?;
        let design_size_fix = r.i32_be()?;

        let mut subfonts = HashMap::new();
        let mut default_subfont = None;
        let mut packets = HashMap::new();

        while !r.is_at_end() {
            let cmd = r.u8()?;
            match cmd {
                248 => break, // POST
                243..=246 => {
                    // FNT_DEF1..4: k[1..4] c[4] s[4] d[4] a[1] l[1] n[a+l]
                    let font_num = r.uint_be((cmd - 242) as usize)?;
                    let _cs = r.u32_be()?;
                    let scale_fix = r.i32_be()?;
                    let design_fix = r.i32_be()?;
                    let area_len = r.u8()? as usize;
                    let name_len = r.u8()? as usize;
                    r.skip(area_len)?;
                    let raw_name = r.bytes(name_len)?;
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
                    let pl = r.u32_be()?;
                    let cc = r.u32_be()?;
                    let tfm_w = r.i32_be()?;
                    let dvi = r.bytes_u64(pl as u64)?.to_vec();
                    packets.insert(
                        cc,
                        VfCharPacket {
                            tfm_width_fix: tfm_w,
                            dvi_program: dvi,
                        },
                    );
                }
                pl_byte if pl_byte < 242 => {
                    // Short packet (`cc[1], tfm[3], dvi[pl]`)
                    let cc = r.u8()? as u32;
                    let tfm_w = r.uint_be(3)? as i32;
                    let dvi = r.bytes(pl_byte as usize)?.to_vec();
                    packets.insert(
                        cc,
                        VfCharPacket {
                            tfm_width_fix: tfm_w,
                            dvi_program: dvi,
                        },
                    );
                }
                other => return Err(format!("unexpected opcode {other} in .vf top level")),
            }
        }
        Ok(Self {
            name,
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
                        pos = pos.saturating_add(slen as usize).min(dvi.len());
                    }
                }
                _ => break,
            }
        }

        Some(ops)
    }
}

fn read_i32_be(bytes: &[u8], pos: &mut usize) -> Result<i32, ReadError> {
    read_sint_be(bytes, pos, 4)
}

fn read_uint_be(bytes: &[u8], pos: &mut usize, k: usize) -> Result<u32, ReadError> {
    let mut r = ByteReader::at(bytes, *pos)?;
    let v = r.uint_be(k)?;
    *pos = r.position();
    Ok(v)
}

fn read_sint_be(bytes: &[u8], pos: &mut usize, k: usize) -> Result<i32, ReadError> {
    let mut r = ByteReader::at(bytes, *pos)?;
    let v = r.sint_be(k)?;
    *pos = r.position();
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_vf() -> Vec<u8> {
        let mut v = vec![247, 202, 3, b'a', b'b', b'c'];
        v.extend_from_slice(&0x1234_5678u32.to_be_bytes());
        v.extend_from_slice(&(10i32 << 20).to_be_bytes());
        // fnt_def1 0: checksum, scale 1.0, design 10pt, area "", name "cmr10"
        v.extend_from_slice(&[243, 0]);
        v.extend_from_slice(&0u32.to_be_bytes());
        v.extend_from_slice(&(1i32 << 20).to_be_bytes());
        v.extend_from_slice(&(10i32 << 20).to_be_bytes());
        v.extend_from_slice(&[0, 5]);
        v.extend_from_slice(b"cmr10");
        // short packet for 'A': set_char 'A', right2 100, xxx1 "zz", set_rule
        let dvi = [
            65u8, 144, 0, 100, 239, 2, b'z', b'z', 132, 0, 1, 0, 0, 0, 2, 0, 0,
        ];
        v.push(dvi.len() as u8);
        v.push(b'A');
        v.extend_from_slice(&[0, 0x80, 0]);
        v.extend_from_slice(&dvi);
        // long packet for 'B': push, down1 -1, set_char 'B', pop
        let dvi = [141u8, 157, 0xff, 66, 142];
        v.push(242);
        v.extend_from_slice(&(dvi.len() as u32).to_be_bytes());
        v.extend_from_slice(&66u32.to_be_bytes());
        v.extend_from_slice(&(1i32 << 19).to_be_bytes());
        v.extend_from_slice(&dvi);
        v.extend_from_slice(&[248, 248, 248]);
        v
    }

    fn expand_all(vf: &VirtualFont) -> usize {
        let at = Scaled::from_pt_int(10);
        (0..=255u8)
            .filter_map(|c| vf.expand_char(c, at, |_, sz, _| Scaled::from_sp(sz.sp() / 2)))
            .map(|ops| ops.len())
            .sum()
    }

    #[test]
    fn parses_and_expands_sample() {
        let vf = VirtualFont::parse("x", &sample_vf()).expect("valid vf");
        assert_eq!(vf.subfonts.len(), 1);
        assert_eq!(vf.packets.len(), 2);
        // 'A': glyph + rule, 'B': glyph.
        assert_eq!(expand_all(&vf), 3);
    }

    // `pl + pos` of a long packet and `pos + slen` of an `xxx4` special wrapped on wasm32.
    #[test]
    fn huge_lengths_are_refused() {
        let mut v = sample_vf();
        let post = v.len() - 3;
        v.truncate(post);
        v.push(242);
        v.extend_from_slice(&0xffff_fff0u32.to_be_bytes());
        v.extend_from_slice(&[0; 8]);
        let e = VirtualFont::parse("x", &v).unwrap_err();
        assert!(e.contains("unexpected end of data"), "{e}");

        let mut vf = VirtualFont::parse("x", &sample_vf()).unwrap();
        let pkt = vf.packets.get_mut(&65).unwrap();
        pkt.dvi_program = vec![65, 242, 0xff, 0xff, 0xff, 0xf0, 66, 66];
        let ops = vf.expand_char(65, Scaled::from_pt_int(10), |_, _, _| Scaled::ONE_PT);
        assert_eq!(ops.map(|o| o.len()), Some(1));
    }

    #[test]
    fn mutated_vfs_never_panic() {
        let good = sample_vf();
        for cut in 0..good.len() {
            if let Ok(vf) = VirtualFont::parse("x", &good[..cut]) {
                expand_all(&vf);
            }
        }
        for byte in 0..good.len() {
            for bit in 0..8 {
                let mut v = good.clone();
                v[byte] ^= 1 << bit;
                if let Ok(vf) = VirtualFont::parse("x", &v) {
                    expand_all(&vf);
                }
            }
            for pat in [0x00u8, 0xff, 0x80, 0xf0] {
                let mut v = good.clone();
                let end = (byte + 4).min(v.len());
                v[byte..end].fill(pat);
                if let Ok(vf) = VirtualFont::parse("x", &v) {
                    expand_all(&vf);
                }
            }
        }
    }
}
