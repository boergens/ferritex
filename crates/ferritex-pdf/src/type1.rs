//! Reading what the PDF writer needs from a Type 1 font program (`.pfb`): its name,
//! bounding box, italic angle, built-in encoding, and the advance width of every glyph
//! (from the `hsbw`/`sbw` command at the start of each charstring).
//!
//! References: Adobe Type 1 Font Format (1990), §7 (eexec and charstring encryption)
//! and §6 (charstring commands).

use std::collections::HashMap;

use ferritex_fonts::ParsedPfb;

#[derive(Clone, Debug)]
pub struct Type1Program {
    pub font_name: String,
    pub bbox: [f64; 4],
    pub italic_angle: f64,
    /// Glyph names of the built-in `/Encoding` array, by code (empty for StandardEncoding).
    pub builtin: Vec<(u8, String)>,
    /// Advance width of each glyph in 1/1000 em (text space units at size 1000).
    pub widths: HashMap<String, f64>,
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
        if let Some(enc) = after_key(&clear_text, "/Encoding") {
            if !enc.trim_start().starts_with("StandardEncoding") {
                let enc = enc.split("readonly").next().unwrap_or(enc);
                let enc = enc.split(" def").next().unwrap_or(enc);
                let toks: Vec<&str> = enc.split_whitespace().collect();
                let mut i = 0;
                while i + 3 < toks.len() {
                    if toks[i] == "dup" && toks[i + 3] == "put" {
                        if let (Ok(code), Some(name)) =
                            (toks[i + 1].parse::<u16>(), toks[i + 2].strip_prefix('/'))
                        {
                            if code < 256 {
                                builtin.push((code as u8, name.to_string()));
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
        let widths = charstring_widths(&private, unit);
        if widths.is_empty() {
            return None;
        }
        Some(Self {
            font_name,
            bbox,
            italic_angle,
            builtin,
            widths,
        })
    }

    pub fn has_glyph(&self, name: &str) -> bool {
        self.widths.contains_key(name)
    }

    pub fn builtin_code(&self, name: &str) -> Option<u8> {
        self.builtin.iter().find(|(_, n)| n == name).map(|(c, _)| *c)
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

/// eexec decryption (r = 55665); the first four plaintext bytes are random and dropped.
fn eexec_decrypt(cipher: &[u8]) -> Vec<u8> {
    // Some fonts store the eexec section in hexadecimal.
    let is_hex = cipher.len() >= 4
        && cipher[..4]
            .iter()
            .all(|b| b.is_ascii_hexdigit() || b.is_ascii_whitespace());
    let bytes: Vec<u8> = if is_hex {
        let digits: Vec<u8> = cipher
            .iter()
            .filter(|b| b.is_ascii_hexdigit())
            .map(|b| (*b as char).to_digit(16).unwrap_or(0) as u8)
            .collect();
        digits.chunks(2).map(|p| (p[0] << 4) | p.get(1).copied().unwrap_or(0)).collect()
    } else {
        cipher.to_vec()
    };
    let mut r: u16 = 55665;
    let mut out = Vec::with_capacity(bytes.len());
    for &c in &bytes {
        let p = c ^ (r >> 8) as u8;
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
        out.push(p);
    }
    if out.len() > 4 {
        out.drain(..4);
    }
    out
}

fn charstring_decrypt(cipher: &[u8], len_iv: usize) -> Vec<u8> {
    let mut r: u16 = 4330;
    let mut out = Vec::with_capacity(cipher.len());
    for &c in cipher {
        let p = c ^ (r >> 8) as u8;
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
        out.push(p);
    }
    if out.len() >= len_iv {
        out.drain(..len_iv);
    } else {
        out.clear();
    }
    out
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if from >= hay.len() || needle.is_empty() {
        return None;
    }
    hay[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn read_token(b: &[u8], i: usize) -> (usize, &[u8]) {
    let start = skip_ws(b, i);
    let mut end = start;
    while end < b.len() && !b[end].is_ascii_whitespace() {
        end += 1;
    }
    (end, &b[start..end])
}

/// Walk `/CharStrings ... begin  /name len RD <bytes> ND ...` and read each glyph's width.
fn charstring_widths(private: &[u8], unit: f64) -> HashMap<String, f64> {
    let mut widths = HashMap::new();
    let len_iv = find(private, b"/lenIV", 0)
        .map(|i| read_token(private, i + 6).1)
        .and_then(|t| std::str::from_utf8(t).ok()?.parse::<i32>().ok())
        .unwrap_or(4);
    let Some(cs) = find(private, b"/CharStrings", 0) else {
        return widths;
    };
    let Some(begin) = find(private, b"begin", cs) else {
        return widths;
    };
    let mut i = begin + 5;
    loop {
        i = skip_ws(private, i);
        if i >= private.len() || private[i] != b'/' {
            break;
        }
        let (after_name, name) = read_token(private, i + 1);
        let (after_len, len_tok) = read_token(private, after_name);
        let Some(len) = std::str::from_utf8(len_tok)
            .ok()
            .and_then(|t| t.parse::<usize>().ok())
        else {
            break;
        };
        let (after_rd, _rd) = read_token(private, after_len);
        let data_start = after_rd + 1; // exactly one space after RD / -|
        let data_end = data_start.saturating_add(len);
        if data_end > private.len() {
            break;
        }
        let cipher = &private[data_start..data_end];
        let plain = if len_iv < 0 {
            cipher.to_vec()
        } else {
            charstring_decrypt(cipher, len_iv as usize)
        };
        if let Some(w) = advance_width(&plain) {
            widths.insert(String::from_utf8_lossy(name).to_string(), w * unit);
        }
        let (after_nd, _nd) = read_token(private, data_end);
        i = after_nd;
    }
    widths
}

/// Interpret the charstring up to `hsbw` (13) or `sbw` (12 7) and return the x advance.
fn advance_width(cs: &[u8]) -> Option<f64> {
    let mut stack: Vec<f64> = Vec::with_capacity(8);
    let mut i = 0;
    while i < cs.len() {
        let v = cs[i];
        match v {
            32..=246 => {
                stack.push(v as f64 - 139.0);
                i += 1;
            }
            247..=250 => {
                let w = *cs.get(i + 1)? as f64;
                stack.push((v as f64 - 247.0) * 256.0 + w + 108.0);
                i += 2;
            }
            251..=254 => {
                let w = *cs.get(i + 1)? as f64;
                stack.push(-(v as f64 - 251.0) * 256.0 - w - 108.0);
                i += 2;
            }
            255 => {
                let b = cs.get(i + 1..i + 5)?;
                stack.push(i32::from_be_bytes([b[0], b[1], b[2], b[3]]) as f64);
                i += 5;
            }
            13 => return stack.get(1).copied(),
            12 => {
                let op2 = *cs.get(i + 1)?;
                match op2 {
                    7 => return stack.get(2).copied(),
                    12 => {
                        let b = stack.pop()?;
                        let a = stack.pop()?;
                        stack.push(if b != 0.0 { a / b } else { 0.0 });
                    }
                    _ => return None,
                }
                i += 2;
            }
            _ => return None,
        }
    }
    None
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

/// Glyphs a charstring builds on through `seac` (accented composites).
fn seac_components(cs: &[u8]) -> Vec<&'static str> {
    let mut stack: Vec<i32> = Vec::with_capacity(8);
    let mut i = 0;
    while i < cs.len() {
        let v = cs[i];
        match v {
            32..=246 => {
                stack.push(v as i32 - 139);
                i += 1;
            }
            247..=250 => {
                let Some(&w) = cs.get(i + 1) else { break };
                stack.push((v as i32 - 247) * 256 + w as i32 + 108);
                i += 2;
            }
            251..=254 => {
                let Some(&w) = cs.get(i + 1) else { break };
                stack.push(-(v as i32 - 251) * 256 - w as i32 - 108);
                i += 2;
            }
            255 => {
                let Some(b) = cs.get(i + 1..i + 5) else { break };
                stack.push(i32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                i += 5;
            }
            12 => {
                if cs.get(i + 1) == Some(&6) && stack.len() >= 5 {
                    let n = stack.len();
                    let (bchar, achar) = (stack[n - 2], stack[n - 1]);
                    return [bchar, achar]
                        .iter()
                        .filter_map(|&c| u8::try_from(c).ok().and_then(standard_encoding_name))
                        .collect();
                }
                stack.clear();
                i += 2;
            }
            _ => {
                stack.clear();
                i += 1;
            }
        }
    }
    Vec::new()
}

fn eexec_encrypt(plain: &[u8]) -> Vec<u8> {
    let mut r: u16 = 55665;
    let mut out = Vec::with_capacity(plain.len() + 4);
    for &p in [0u8, 0, 0, 0].iter().chain(plain.iter()) {
        let c = p ^ (r >> 8) as u8;
        r = (c as u16).wrapping_add(r).wrapping_mul(52845).wrapping_add(22719);
        out.push(c);
    }
    out
}

/// A copy of the font program with only the glyphs in `keep` (plus `.notdef` and the
/// components of any `seac` composite kept). Subrs are kept whole. Returns the new font file
/// and its Length1/2/3, or `None` if the program cannot be subset (then embed it whole).
pub fn subset(pfb: &ParsedPfb, keep: &std::collections::BTreeSet<String>) -> Option<(Vec<u8>, usize, usize, usize)> {
    let raw = &pfb.raw_stream;
    let l1 = pfb.length1.min(raw.len());
    let l2 = pfb.length2.min(raw.len() - l1);
    let clear = &raw[..l1];
    let trailer = &raw[l1 + l2..];
    let private = eexec_decrypt(&raw[l1..l1 + l2]);

    let len_iv = find(&private, b"/lenIV", 0)
        .map(|i| read_token(&private, i + 6).1)
        .and_then(|t| std::str::from_utf8(t).ok()?.parse::<i32>().ok())
        .unwrap_or(4);
    let cs_key = find(&private, b"/CharStrings", 0)?;
    let begin = find(&private, b"begin", cs_key)? + 5;

    // Collect every entry: name -> (byte range of the whole entry, decrypted charstring).
    let mut entries: Vec<(String, std::ops::Range<usize>, Vec<u8>)> = Vec::new();
    let mut i = begin;
    let end_of_entries;
    loop {
        let j = skip_ws(&private, i);
        if j >= private.len() || private[j] != b'/' {
            end_of_entries = j;
            break;
        }
        let (after_name, name) = read_token(&private, j + 1);
        let (after_len, len_tok) = read_token(&private, after_name);
        let len = std::str::from_utf8(len_tok).ok()?.parse::<usize>().ok()?;
        let (after_rd, _) = read_token(&private, after_len);
        let data_start = after_rd + 1;
        let data_end = data_start.checked_add(len)?;
        if data_end > private.len() {
            return None;
        }
        let (after_nd, _) = read_token(&private, data_end);
        let plain = if len_iv < 0 {
            private[data_start..data_end].to_vec()
        } else {
            charstring_decrypt(&private[data_start..data_end], len_iv as usize)
        };
        entries.push((String::from_utf8_lossy(name).into_owned(), j..after_nd, plain));
        i = after_nd;
    }
    if entries.is_empty() {
        return None;
    }

    let mut wanted: std::collections::BTreeSet<String> = keep.clone();
    wanted.insert(String::from(".notdef"));
    for (name, _, plain) in &entries {
        if keep.contains(name) {
            for comp in seac_components(plain) {
                wanted.insert(comp.to_string());
            }
        }
    }
    let kept: Vec<&(String, std::ops::Range<usize>, Vec<u8>)> =
        entries.iter().filter(|(n, _, _)| wanted.contains(n)).collect();

    let mut new_private = Vec::with_capacity(private.len());
    new_private.extend_from_slice(&private[..cs_key]);
    new_private.extend_from_slice(format!("/CharStrings {} dict dup begin", kept.len()).as_bytes());
    for (_, range, _) in &kept {
        new_private.push(b'\n');
        new_private.extend_from_slice(&private[range.clone()]);
    }
    new_private.push(b'\n');
    new_private.extend_from_slice(&private[end_of_entries..]);

    let encrypted = eexec_encrypt(&new_private);
    let mut out = Vec::with_capacity(clear.len() + encrypted.len() + trailer.len());
    out.extend_from_slice(clear);
    out.extend_from_slice(&encrypted);
    out.extend_from_slice(trailer);
    Some((out, clear.len(), encrypted.len(), trailer.len()))
}
