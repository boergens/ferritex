//! Reading what the PDF writer needs from a Type 1 font program (`.pfb`): its name,
//! bounding box, italic angle, built-in encoding, and the advance width of every glyph
//! (from the `hsbw`/`sbw` command at the start of each charstring), plus single-pass
//! charstring indexing so subsetting never re-decrypts `eexec` or charstrings.
//!
//! References: Adobe Type 1 Font Format (1990), §7 (eexec and charstring encryption)
//! and §6 (charstring commands).

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use ferritex_fonts::ParsedPfb;

#[derive(Clone, Debug)]
pub(crate) struct CharStringEntry {
    pub name: Box<str>,
    pub range: Range<usize>,
    pub seac: [Option<&'static str>; 2],
}

#[derive(Clone, Debug)]
pub struct Type1Program {
    pub font_name: String,
    pub bbox: [f64; 4],
    pub italic_angle: f64,
    /// Glyph names of the built-in `/Encoding` array, by code (empty for StandardEncoding).
    pub builtin: Vec<(u8, String)>,
    builtin_by_name: HashMap<String, u8>,
    /// Advance width of each glyph in 1/1000 em (text space units at size 1000).
    pub widths: HashMap<String, f64>,
    pub(crate) private: Arc<[u8]>,
    pub(crate) cs_key: usize,
    pub(crate) end_of_entries: usize,
    pub(crate) entries: Arc<Vec<CharStringEntry>>,
}

impl Type1Program {
    pub fn parse(pfb: &ParsedPfb) -> Option<Self> {
        let raw = &pfb.raw_stream;
        let l1 = pfb.length1.min(raw.len());
        let l2 = pfb.length2.min(raw.len() - l1);
        let clear = &raw[..l1];
        let clear_text = String::from_utf8_lossy(clear);

        let font_name = after_key(&clear_text, "/FontName")
            .and_then(|rest| rest.trim_start().strip_prefix('/'))
            .map(|n| n.split(|c: char| c.is_whitespace()).next().unwrap_or("").to_string())
            .unwrap_or_default();
        let bbox = after_key(&clear_text, "/FontBBox")
            .map(|rest| {
                let nums = numbers_in_brackets(rest);
                if nums.len() >= 4 {
                    [nums[0], nums[1], nums[2], nums[3]]
                } else {
                    [0.0, -250.0, 1000.0, 750.0]
                }
            })
            .unwrap_or([0.0, -250.0, 1000.0, 750.0]);
        let italic_angle = after_key(&clear_text, "/ItalicAngle")
            .and_then(|rest| rest.split_whitespace().next())
            .and_then(|t| t.parse::<f64>().ok())
            .unwrap_or(0.0);
        let matrix_scale = after_key(&clear_text, "/FontMatrix")
            .map(numbers_in_brackets)
            .and_then(|n| n.first().copied())
            .filter(|a| *a > 0.0)
            .unwrap_or(0.001);
        let unit = matrix_scale * 1000.0;

        let mut builtin = Vec::new();
        let mut builtin_by_name = HashMap::new();
        if let Some(enc) = after_key(&clear_text, "/Encoding") {
            if !enc.trim_start().starts_with("StandardEncoding") {
                let enc = enc.split("readonly").next().unwrap_or(enc);
                let enc = enc.split(" def").next().unwrap_or(enc);
                let mut toks: Vec<&str> = Vec::new();
                for ws_tok in enc.split_whitespace() {
                    if let Some(slash_pos) = ws_tok[1..].find('/').map(|p| p + 1) {
                        if !ws_tok.starts_with('/') {
                            toks.push(&ws_tok[..slash_pos]);
                            toks.push(&ws_tok[slash_pos..]);
                            continue;
                        }
                    }
                    toks.push(ws_tok);
                }
                let mut i = 0;
                while i + 3 < toks.len() {
                    if toks[i] == "dup" && toks[i + 3] == "put" {
                        if let (Ok(code), Some(name)) =
                            (toks[i + 1].parse::<u16>(), toks[i + 2].strip_prefix('/'))
                        {
                            if code < 256 {
                                let name_s = name.to_string();
                                builtin_by_name.entry(name_s.clone()).or_insert(code as u8);
                                builtin.push((code as u8, name_s));
                            }
                        }
                        i += 4;
                    } else {
                        i += 1;
                    }
                }
            }
        }

        let private = eexec_decrypt(&raw[l1..l1 + l2]);
        let (widths, cs_key, end_of_entries, entries) = parse_charstrings(&private, unit)?;
        if widths.is_empty() {
            return None;
        }
        Some(Self {
            font_name,
            bbox,
            italic_angle,
            builtin,
            builtin_by_name,
            widths,
            private: Arc::from(private.into_boxed_slice()),
            cs_key,
            end_of_entries,
            entries: Arc::new(entries),
        })
    }

    #[inline]
    pub fn has_glyph(&self, name: &str) -> bool {
        self.widths.contains_key(name)
    }

    #[inline]
    pub fn builtin_code(&self, name: &str) -> Option<u8> {
        self.builtin_by_name.get(name).copied()
    }
}

fn after_key<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.find(key).map(|i| &text[i + key.len()..])
}

fn numbers_in_brackets(rest: &str) -> Vec<f64> {
    let rest = rest.trim_start();
    let body = rest
        .strip_prefix('{')
        .or_else(|| rest.strip_prefix('['))
        .unwrap_or(rest);
    let end = body.find(['}', ']']).unwrap_or(body.len());
    body[..end]
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect()
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// eexec decryption (r = 55665); the first four plaintext bytes are random and dropped.
fn eexec_decrypt(cipher: &[u8]) -> Vec<u8> {
    // Some fonts store the eexec section in hexadecimal.
    let is_hex = cipher.len() >= 4
        && cipher[..4]
            .iter()
            .all(|b| b.is_ascii_hexdigit() || b.is_ascii_whitespace());
    if is_hex {
        let mut r: u16 = 55665;
        let mut out = Vec::with_capacity(cipher.len() / 2);
        let mut hi: Option<u8> = None;
        let mut skipped = 0usize;
        for &b in cipher {
            let Some(nib) = hex_nibble(b) else { continue };
            if let Some(h) = hi.take() {
                let c = (h << 4) | nib;
                let p = c ^ (r >> 8) as u8;
                r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
                if skipped < 4 {
                    skipped += 1;
                } else {
                    out.push(p);
                }
            } else {
                hi = Some(nib);
            }
        }
        if let Some(h) = hi {
            let c = h << 4;
            let p = c ^ (r >> 8) as u8;
            if skipped >= 4 {
                out.push(p);
            }
        }
        return out;
    }

    let mut r: u16 = 55665;
    if cipher.len() <= 4 {
        return Vec::new();
    }
    for &c in &cipher[..4] {
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
    }
    let mut out = Vec::with_capacity(cipher.len() - 4);
    for &c in &cipher[4..] {
        let p = c ^ (r >> 8) as u8;
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
        out.push(p);
    }
    out
}

/// Streaming charstring decryptor: zero heap allocations per glyph.
struct CharStringStream<'a> {
    cipher: &'a [u8],
    pos: usize,
    r: u16,
    encrypted: bool,
}

impl<'a> CharStringStream<'a> {
    #[inline]
    fn new(cipher: &'a [u8], len_iv: i32) -> Option<Self> {
        if len_iv < 0 {
            return Some(Self {
                cipher,
                pos: 0,
                r: 4330,
                encrypted: false,
            });
        }
        let skip = len_iv as usize;
        if cipher.len() < skip {
            return None;
        }
        let mut r: u16 = 4330;
        for &c in &cipher[..skip] {
            r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
        }
        Some(Self {
            cipher,
            pos: skip,
            r,
            encrypted: true,
        })
    }

    #[inline]
    fn next_byte(&mut self) -> Option<u8> {
        let &c = self.cipher.get(self.pos)?;
        self.pos += 1;
        if self.encrypted {
            let p = c ^ (self.r >> 8) as u8;
            self.r = (c as u16)
                .wrapping_add(self.r)
                .wrapping_mul(52845)
                .wrapping_add(22719);
            Some(p)
        } else {
            Some(c)
        }
    }
}

#[inline]
fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let (&first, rest) = needle.split_first()?;
    if from >= hay.len() || hay.len() - from < needle.len() {
        return None;
    }
    let end = hay.len() - needle.len() + 1;
    let mut pos = from;
    while let Some(rel) = hay[pos..end].iter().position(|&b| b == first) {
        let idx = pos + rel;
        if &hay[idx + 1..idx + needle.len()] == rest {
            return Some(idx);
        }
        pos = idx + 1;
    }
    None
}

#[inline]
fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

#[inline]
fn read_token(b: &[u8], i: usize) -> (usize, &[u8]) {
    let start = skip_ws(b, i);
    let mut end = start;
    while end < b.len() && !b[end].is_ascii_whitespace() {
        end += 1;
    }
    (end, &b[start..end])
}

fn parse_subrs<'a>(private: &'a [u8], end: usize) -> Vec<Option<&'a [u8]>> {
    let Some(spos) = find(&private[..end], b"/Subrs", 0) else {
        return Vec::new();
    };
    let (mut i, cnt_tok) = read_token(&private[..end], spos + 6);
    let cap = std::str::from_utf8(cnt_tok)
        .ok()
        .and_then(|t| t.parse::<usize>().ok())
        .unwrap_or(0)
        .min(65536);
    if cap == 0 {
        return Vec::new();
    }
    let mut subrs = vec![None; cap];
    while let Some(dpos) = find(&private[..end], b"dup", i) {
        if dpos > i && !private[dpos - 1].is_ascii_whitespace() {
            i = dpos + 3;
            continue;
        }
        let (after_idx, idx_tok) = read_token(&private[..end], dpos + 3);
        let (after_len, len_tok) = read_token(&private[..end], after_idx);
        let (Some(idx), Some(len)) = (
            std::str::from_utf8(idx_tok)
                .ok()
                .and_then(|t| t.parse::<usize>().ok()),
            std::str::from_utf8(len_tok)
                .ok()
                .and_then(|t| t.parse::<usize>().ok()),
        ) else {
            i = dpos + 3;
            continue;
        };
        let (after_rd, _) = read_token(&private[..end], after_len);
        let data_start = after_rd + 1;
        let Some(data_end) = data_start.checked_add(len) else {
            break;
        };
        if data_end > end {
            break;
        }
        if idx < subrs.len() {
            subrs[idx] = Some(&private[data_start..data_end]);
        }
        let (after_np, _) = read_token(&private[..end], data_end);
        i = after_np;
    }
    subrs
}

/// Walk `/CharStrings ... begin  /name len RD <bytes> ND ...` once, extracting each glyph's
/// advance width, byte range in `private`, and any `seac` composite dependencies.
fn parse_charstrings(
    private: &[u8],
    unit: f64,
) -> Option<(HashMap<String, f64>, usize, usize, Vec<CharStringEntry>)> {
    let len_iv = find(private, b"/lenIV", 0)
        .map(|i| read_token(private, i + 6).1)
        .and_then(|t| std::str::from_utf8(t).ok()?.parse::<i32>().ok())
        .unwrap_or(4);
    let cs_key = find(private, b"/CharStrings", 0)?;
    let subrs = parse_subrs(private, cs_key);
    let begin = find(private, b"begin", cs_key)? + 5;

    let mut widths = HashMap::with_capacity(256);
    let mut entries = Vec::with_capacity(256);
    let mut i = begin;
    let end_of_entries;
    loop {
        let j = skip_ws(private, i);
        if j >= private.len() || private[j] != b'/' {
            end_of_entries = j;
            break;
        }
        let (after_name, name) = read_token(private, j + 1);
        let (after_len, len_tok) = read_token(private, after_name);
        let Some(len) = std::str::from_utf8(len_tok)
            .ok()
            .and_then(|t| t.parse::<usize>().ok())
        else {
            end_of_entries = j;
            break;
        };
        let (after_rd, _rd) = read_token(private, after_len);
        let data_start = after_rd + 1; // one space after RD / -|
        let Some(data_end) = data_start.checked_add(len) else {
            end_of_entries = j;
            break;
        };
        if data_end > private.len() {
            end_of_entries = j;
            break;
        }
        let (after_nd, _nd) = read_token(private, data_end);
        let cipher = &private[data_start..data_end];
        let name_str = String::from_utf8_lossy(name).into_owned();

        let mut seac = [None, None];
        if let Some(mut stream) = CharStringStream::new(cipher, len_iv) {
            let (w_opt, s_comp) = inspect_charstring(&mut stream, &subrs, len_iv);
            seac = s_comp;
            if let Some(w) = w_opt {
                widths.insert(name_str.clone(), w * unit);
            }
        }
        entries.push(CharStringEntry {
            name: name_str.into_boxed_str(),
            range: j..after_nd,
            seac,
        });
        i = after_nd;
    }
    Some((widths, cs_key, end_of_entries, entries))
}

/// Interpret a charstring stream without heap allocation: extract advance width (`hsbw` 13 or
/// `sbw` 12 7, including inside `/Subrs` via `callsubr` 10) and any `seac` (`12 6`) composite
/// component names.
fn inspect_charstring(
    s: &mut CharStringStream<'_>,
    subrs: &[Option<&[u8]>],
    len_iv: i32,
) -> (Option<f64>, [Option<&'static str>; 2]) {
    let mut fstack = [0.0f64; 24];
    let mut flen = 0usize;
    let mut width: Option<f64> = None;
    let mut width_failed = false;
    let mut seac = [None, None];
    inspect_charstring_rec(
        s,
        subrs,
        len_iv,
        &mut fstack,
        &mut flen,
        &mut width,
        &mut width_failed,
        &mut seac,
        0,
    );
    (width, seac)
}

#[allow(clippy::too_many_arguments)]
fn inspect_charstring_rec(
    s: &mut CharStringStream<'_>,
    subrs: &[Option<&[u8]>],
    len_iv: i32,
    fstack: &mut [f64; 24],
    flen: &mut usize,
    width: &mut Option<f64>,
    width_failed: &mut bool,
    seac: &mut [Option<&'static str>; 2],
    depth: u8,
) -> bool {
    while let Some(v) = s.next_byte() {
        match v {
            32..=246 => {
                if *flen < fstack.len() {
                    fstack[*flen] = v as f64 - 139.0;
                    *flen += 1;
                }
            }
            247..=250 => {
                let Some(w) = s.next_byte() else { break };
                if *flen < fstack.len() {
                    fstack[*flen] = (v as f64 - 247.0) * 256.0 + w as f64 + 108.0;
                    *flen += 1;
                }
            }
            251..=254 => {
                let Some(w) = s.next_byte() else { break };
                if *flen < fstack.len() {
                    fstack[*flen] = -(v as f64 - 251.0) * 256.0 - w as f64 - 108.0;
                    *flen += 1;
                }
            }
            255 => {
                let (Some(b0), Some(b1), Some(b2), Some(b3)) =
                    (s.next_byte(), s.next_byte(), s.next_byte(), s.next_byte())
                else {
                    break;
                };
                if *flen < fstack.len() {
                    fstack[*flen] = i32::from_be_bytes([b0, b1, b2, b3]) as f64;
                    *flen += 1;
                }
            }
            10 => {
                // callsubr
                if *flen >= 1 && depth < 8 {
                    *flen -= 1;
                    let idx = fstack[*flen] as isize;
                    if let Some(Some(sub_cipher)) = usize::try_from(idx).ok().and_then(|u| subrs.get(u))
                    {
                        if let Some(mut sub_s) = CharStringStream::new(sub_cipher, len_iv) {
                            if inspect_charstring_rec(
                                &mut sub_s,
                                subrs,
                                len_iv,
                                fstack,
                                flen,
                                width,
                                width_failed,
                                seac,
                                depth + 1,
                            ) {
                                return true;
                            }
                            continue;
                        }
                    }
                }
                if width.is_none() {
                    *width_failed = true;
                }
                *flen = 0;
            }
            11 => return false, // return from subr
            13 => {
                if width.is_none() && !*width_failed && *flen >= 2 {
                    *width = Some(fstack[*flen - 1]);
                }
                *flen = 0;
            }
            14 => return true, // endchar
            12 => {
                let Some(op2) = s.next_byte() else { break };
                match op2 {
                    6 => {
                        if *flen >= 5 {
                            let bchar = fstack[*flen - 2] as i32;
                            let achar = fstack[*flen - 1] as i32;
                            *seac = [
                                u8::try_from(bchar).ok().and_then(standard_encoding_name),
                                u8::try_from(achar).ok().and_then(standard_encoding_name),
                            ];
                        }
                        return true;
                    }
                    7 => {
                        if width.is_none() && !*width_failed && *flen >= 4 {
                            *width = Some(fstack[*flen - 2]);
                        } else if width.is_none() && !*width_failed && *flen >= 3 {
                            *width = Some(fstack[2]);
                        }
                        *flen = 0;
                    }
                    12 => {
                        if *flen >= 2 {
                            let b = fstack[*flen - 1];
                            let a = fstack[*flen - 2];
                            fstack[*flen - 2] = if b != 0.0 { a / b } else { 0.0 };
                            *flen -= 1;
                        } else {
                            if width.is_none() {
                                *width_failed = true;
                            }
                            *flen = 0;
                        }
                    }
                    16 => {
                        // callothersubr (e.g. hint replacement `3 0 callothersubr`): pop args + count + subr#
                        if *flen >= 2 {
                            let n_args = (fstack[*flen - 2] as usize).min(*flen - 2);
                            *flen -= 2 + n_args;
                        } else {
                            *flen = 0;
                        }
                    }
                    17 => {
                        // pop from PostScript stack (push placeholder 0 so stack depth stays aligned)
                        if *flen < fstack.len() {
                            fstack[*flen] = 0.0;
                            *flen += 1;
                        }
                    }
                    _ => {
                        if width.is_none() {
                            *width_failed = true;
                        }
                        *flen = 0;
                    }
                }
            }
            _ => {
                if width.is_none() {
                    *width_failed = true;
                }
                *flen = 0;
            }
        }
    }
    false
}

#[cfg(test)]
fn advance_width(cs: &[u8]) -> Option<f64> {
    let mut s = CharStringStream::new(cs, -1)?;
    inspect_charstring(&mut s, &[], -1).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_charstring_numbers_and_hsbw() {
        // 0 500 hsbw: 0 -> 139, 500 -> 247+((500-108)>>8)=248, (500-108)&255=136
        assert_eq!(advance_width(&[139, 248, 136, 13]), Some(500.0));
        // -20 278 hsbw with a negative two-byte number: -20 -> 119
        assert_eq!(advance_width(&[119, 247, 170, 13]), Some(278.0));
        // sbw: sbx sby wx wy 12 7
        assert_eq!(advance_width(&[139, 139, 248, 136, 139, 12, 7]), Some(500.0));
    }

    #[test]
    fn eexec_round_trip() {
        // Encrypt "abcd" + payload with the eexec key and decrypt it again.
        let plain = b"\x01\x02\x03\x04/lenIV 4 def";
        let mut r: u16 = 55665;
        let cipher: Vec<u8> = plain
            .iter()
            .map(|&p| {
                let c = p ^ (r >> 8) as u8;
                r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
                c
            })
            .collect();
        assert_eq!(eexec_decrypt(&cipher), b"/lenIV 4 def");
    }
}

/// Adobe StandardEncoding (PLRM appendix E), needed to resolve `seac` accent composites.
fn standard_encoding_name(code: u8) -> Option<&'static str> {
    const LOW: [&str; 95] = [
        "space", "exclam", "quotedbl", "numbersign", "dollar", "percent", "ampersand",
        "quoteright", "parenleft", "parenright", "asterisk", "plus", "comma", "hyphen", "period",
        "slash", "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine",
        "colon", "semicolon", "less", "equal", "greater", "question", "at", "A", "B", "C", "D",
        "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S", "T", "U", "V",
        "W", "X", "Y", "Z", "bracketleft", "backslash", "bracketright", "asciicircum",
        "underscore", "quoteleft", "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m",
        "n", "o", "p", "q", "r", "s", "t", "u", "v", "w", "x", "y", "z", "braceleft", "bar",
        "braceright", "asciitilde",
    ];
    if (32..=126).contains(&code) {
        return Some(LOW[(code - 32) as usize]);
    }
    Some(match code {
        161 => "exclamdown", 162 => "cent", 163 => "sterling", 164 => "fraction", 165 => "yen",
        166 => "florin", 167 => "section", 168 => "currency", 169 => "quotesingle",
        170 => "quotedblleft", 171 => "guillemotleft", 172 => "guilsinglleft",
        173 => "guilsinglright", 174 => "fi", 175 => "fl", 177 => "endash", 178 => "dagger",
        179 => "daggerdbl", 180 => "periodcentered", 182 => "paragraph", 183 => "bullet",
        184 => "quotesinglbase", 185 => "quotedblbase", 186 => "quotedblright",
        187 => "guillemotright", 188 => "ellipsis", 189 => "perthousand", 191 => "questiondown",
        193 => "grave", 194 => "acute", 195 => "circumflex", 196 => "tilde", 197 => "macron",
        198 => "breve", 199 => "dotaccent", 200 => "dieresis", 202 => "ring", 203 => "cedilla",
        205 => "hungarumlaut", 206 => "ogonek", 207 => "caron", 208 => "emdash", 225 => "AE",
        227 => "ordfeminine", 232 => "Lslash", 233 => "Oslash", 234 => "OE", 235 => "ordmasculine",
        241 => "ae", 245 => "dotlessi", 248 => "lslash", 249 => "oslash", 250 => "oe",
        251 => "germandbls",
        _ => return None,
    })
}

fn eexec_encrypt(plain: &[u8]) -> Vec<u8> {
    let mut r: u16 = 55665;
    let mut out = Vec::with_capacity(plain.len() + 4);
    for &p in &[0u8, 0, 0, 0] {
        let c = p ^ (r >> 8) as u8;
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
        out.push(c);
    }
    for &p in plain {
        let c = p ^ (r >> 8) as u8;
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
        out.push(c);
    }
    out
}

/// Subset a font program using the charstring index already parsed by [`Type1Program::parse`]
/// (zero re-decryption of `eexec` or charstrings).
pub fn subset_program(
    pfb: &ParsedPfb,
    prog: &Type1Program,
    keep: &BTreeSet<String>,
) -> Option<(Vec<u8>, usize, usize, usize)> {
    if prog.entries.is_empty() {
        return None;
    }
    let raw = &pfb.raw_stream;
    let l1 = pfb.length1.min(raw.len());
    let l2 = pfb.length2.min(raw.len() - l1);
    let clear = &raw[..l1];
    let trailer = &raw[l1 + l2..];
    let private = &prog.private[..];

    let mut extra: [&str; 64] = [""; 64];
    let mut extra_len = 0usize;
    for e in prog.entries.iter() {
        if keep.contains(e.name.as_ref()) {
            for comp in e.seac.into_iter().flatten() {
                if !keep.contains(comp) && !extra[..extra_len].contains(&comp) && extra_len < extra.len() {
                    extra[extra_len] = comp;
                    extra_len += 1;
                }
            }
        }
    }

    let is_wanted = |name: &str| -> bool {
        name == ".notdef" || keep.contains(name) || extra[..extra_len].contains(&name)
    };
    let kept_count = prog.entries.iter().filter(|e| is_wanted(&e.name)).count();
    let kept_bytes: usize = prog
        .entries
        .iter()
        .filter(|e| is_wanted(&e.name))
        .map(|e| e.range.len() + 1)
        .sum();

    let hdr = format!("/CharStrings {kept_count} dict dup begin");
    let tail = &private[prog.end_of_entries..];
    let mut new_private =
        Vec::with_capacity(prog.cs_key + hdr.len() + kept_bytes + 1 + tail.len());
    new_private.extend_from_slice(&private[..prog.cs_key]);
    new_private.extend_from_slice(hdr.as_bytes());
    for e in prog.entries.iter() {
        if is_wanted(&e.name) {
            new_private.push(b'\n');
            new_private.extend_from_slice(&private[e.range.clone()]);
        }
    }
    new_private.push(b'\n');
    new_private.extend_from_slice(tail);

    let encrypted = eexec_encrypt(&new_private);
    let mut out = Vec::with_capacity(clear.len() + encrypted.len() + trailer.len());
    out.extend_from_slice(clear);
    out.extend_from_slice(&encrypted);
    out.extend_from_slice(trailer);
    Some((out, clear.len(), encrypted.len(), trailer.len()))
}

#[allow(dead_code)]
pub fn subset(
    pfb: &ParsedPfb,
    keep: &BTreeSet<String>,
) -> Option<(Vec<u8>, usize, usize, usize)> {
    let prog = Type1Program::parse(pfb)?;
    subset_program(pfb, &prog, keep)
}
