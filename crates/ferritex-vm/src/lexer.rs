use std::sync::Arc;

use ferritex_core::{
    CatCode, CountReg, Eqtb, FileId, SourceSpan, SymbolInterner, Token, TokenKind,
};

/// Knuth's three lexical scanner states (`N`, `S`, `M`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ScannerState {
    #[default]
    NewLine,
    SkipBlanks,
    MidLine,
}

#[derive(Clone, Debug)]
pub enum InputFrame {
    Source {
        file_id: FileId,
        bytes: Arc<[u8]>,
        pos: usize,
        line: u32,
        state: ScannerState,
        is_scantokens: bool,
    },
    Tokens {
        tokens: Vec<Token>,
        cursor: usize,
    },
}

impl InputFrame {
    pub fn from_source(
        file_id: FileId,
        bytes: Arc<[u8]>,
        start_pos: usize,
        start_line: u32,
    ) -> Self {
        Self::Source {
            file_id,
            bytes,
            pos: start_pos,
            line: start_line.max(1),
            state: ScannerState::NewLine,
            is_scantokens: false,
        }
    }

    pub fn from_scantokens(bytes: Arc<[u8]>, line: u32) -> Self {
        Self::Source {
            file_id: FileId::BUILTIN,
            bytes,
            pos: 0,
            line,
            state: ScannerState::NewLine,
            is_scantokens: true,
        }
    }

    /// Read next raw token dynamically consulting `eqtb`'s live `\catcode` table,
    /// `\endlinechar` (crucial for `latex.ltx` `\endlinechar=-1` and `\ExplSyntaxOn` `\endlinechar=32`!),
    /// Knuth `^^` caret/hex escapes, and UTF-8 / active-byte sequences (`utf8.def`).
    pub fn next_raw_token(
        &mut self,
        eqtb: &Eqtb,
        interner: &mut SymbolInterner,
        par_cs: ferritex_core::CsId,
    ) -> Option<Token> {
        match self {
            InputFrame::Tokens { tokens, cursor } => {
                if *cursor < tokens.len() {
                    let t = tokens[*cursor];
                    *cursor += 1;
                    Some(t)
                } else {
                    None
                }
            }
            InputFrame::Source {
                file_id,
                bytes,
                pos,
                line,
                state,
                ..
            } => {
                let len = bytes.len();
                while *pos < len {
                    let token_start = *pos as u32;

                    // Handle physical line ending (`\n` or `\r\n`) via TeX's `\endlinechar` parameter!
                    if bytes[*pos] == b'\n' || bytes[*pos] == b'\r' {
                        let first_nl = bytes[*pos];
                        *pos += 1;
                        if first_nl == b'\r' && *pos < len && bytes[*pos] == b'\n' {
                            *pos += 1;
                        }
                        let cur_line = *line;
                        *line += 1;
                        let prev_state = *state;
                        *state = ScannerState::NewLine;

                        let elc = eqtb.count(CountReg::ENDLINE_CHAR);
                        if !(0..=255).contains(&elc) {
                            // `\endlinechar = -1`: suppress end-of-line character completely!
                            continue;
                        }
                        let el_ch = (elc as u8) as char;
                        let el_cat = eqtb.catcode(el_ch);
                        let span = SourceSpan::new(*file_id, token_start, *pos as u32, cur_line);

                        match el_cat {
                            CatCode::Ignored | CatCode::Invalid => continue,
                            CatCode::EndOfLine => match prev_state {
                                ScannerState::NewLine => {
                                    return Some(Token::new(TokenKind::ControlSeq(par_cs), span));
                                }
                                ScannerState::MidLine => {
                                    let sp_cat = eqtb.catcode(' ');
                                    if matches!(sp_cat, CatCode::Ignored | CatCode::Invalid) {
                                        continue;
                                    }
                                    return Some(Token::new(
                                        TokenKind::Char {
                                            ch: ' ',
                                            cat: sp_cat,
                                        },
                                        span,
                                    ));
                                }
                                ScannerState::SkipBlanks => continue,
                            },
                            CatCode::Space => {
                                if prev_state == ScannerState::MidLine {
                                    return Some(Token::new(
                                        TokenKind::Char {
                                            ch: el_ch,
                                            cat: CatCode::Space,
                                        },
                                        span,
                                    ));
                                }
                                continue;
                            }
                            other_cat => {
                                // E.g. `\obeylines` (`\catcode`\^^M=\active`)!
                                return Some(Token::new(
                                    TokenKind::Char {
                                        ch: el_ch,
                                        cat: other_cat,
                                    },
                                    span,
                                ));
                            }
                        }
                    }

                    // Strip trailing spaces right before physical EOL (Knuth TeX §343 input_ln rule!)
                    if bytes[*pos] == b' ' && only_spaces_to_eol(&bytes[*pos..]) {
                        while *pos < len && bytes[*pos] == b' ' {
                            *pos += 1;
                        }
                        continue;
                    }

                    // Support `utf8.def` active-byte UTF-8 mode if byte `0xC2..=0xF4` was explicitly made `Active`
                    let b0 = bytes[*pos];
                    if (0xc2..=0xf4).contains(&b0) && eqtb.catcode(b0 as char) == CatCode::Active {
                        *pos += 1;
                        *state = ScannerState::MidLine;
                        let span = SourceSpan::new(*file_id, token_start, *pos as u32, *line);
                        return Some(Token::new(
                            TokenKind::Char {
                                ch: b0 as char,
                                cat: CatCode::Active,
                            },
                            span,
                        ));
                    }

                    let ch = decode_char_with_caret(bytes, pos, eqtb);
                    let cat = eqtb.catcode(ch);

                    match cat {
                        CatCode::Ignored | CatCode::Invalid => continue,
                        CatCode::Comment => {
                            while *pos < len {
                                let b = bytes[*pos];
                                *pos += 1;
                                if b == b'\n' {
                                    *line += 1;
                                    break;
                                }
                                if b == b'\r' {
                                    if *pos < len && bytes[*pos] == b'\n' {
                                        *pos += 1;
                                    }
                                    *line += 1;
                                    break;
                                }
                            }
                            *state = ScannerState::NewLine;
                            continue;
                        }
                        CatCode::EndOfLine => {
                            // E.g. explicit `^^M` inside a line
                            let prev_state = *state;
                            *state = ScannerState::NewLine;
                            let span = SourceSpan::new(*file_id, token_start, *pos as u32, *line);
                            match prev_state {
                                ScannerState::NewLine => {
                                    return Some(Token::new(TokenKind::ControlSeq(par_cs), span));
                                }
                                ScannerState::MidLine => {
                                    let sp_cat = eqtb.catcode(' ');
                                    if matches!(sp_cat, CatCode::Ignored | CatCode::Invalid) {
                                        continue;
                                    }
                                    return Some(Token::new(
                                        TokenKind::Char {
                                            ch: ' ',
                                            cat: sp_cat,
                                        },
                                        span,
                                    ));
                                }
                                ScannerState::SkipBlanks => continue,
                            }
                        }
                        CatCode::Space => {
                            if *state == ScannerState::MidLine {
                                *state = ScannerState::SkipBlanks;
                                let span =
                                    SourceSpan::new(*file_id, token_start, *pos as u32, *line);
                                return Some(Token::new(
                                    TokenKind::Char {
                                        ch: ' ',
                                        cat: CatCode::Space,
                                    },
                                    span,
                                ));
                            }
                            continue;
                        }
                        CatCode::Escape => {
                            if *pos >= len {
                                let empty_id = interner.intern("");
                                let span =
                                    SourceSpan::new(*file_id, token_start, *pos as u32, *line);
                                return Some(Token::new(TokenKind::ControlSeq(empty_id), span));
                            }
                            // Check `\` immediately before physical EOL
                            if bytes[*pos] == b'\n' || bytes[*pos] == b'\r' {
                                let cs_id = interner.intern(" ");
                                *state = ScannerState::MidLine;
                                let span =
                                    SourceSpan::new(*file_id, token_start, *pos as u32, *line);
                                return Some(Token::new(TokenKind::ControlSeq(cs_id), span));
                            }

                            let first = decode_char_with_caret(bytes, pos, eqtb);
                            let first_cat = eqtb.catcode(first);
                            if first_cat == CatCode::Letter {
                                let mut name = String::new();
                                name.push(first);
                                while *pos < len {
                                    if bytes[*pos] == b'\n' || bytes[*pos] == b'\r' {
                                        break;
                                    }
                                    let peek_pos = *pos;
                                    let c2 = decode_char_with_caret(bytes, pos, eqtb);
                                    if eqtb.catcode(c2) == CatCode::Letter {
                                        name.push(c2);
                                    } else {
                                        *pos = peek_pos;
                                        break;
                                    }
                                }
                                *state = ScannerState::SkipBlanks;
                                let cs_id = interner.intern(&name);
                                let span =
                                    SourceSpan::new(*file_id, token_start, *pos as u32, *line);
                                return Some(Token::new(TokenKind::ControlSeq(cs_id), span));
                            } else {
                                let mut single = [0u8; 4];
                                let s = first.encode_utf8(&mut single);
                                let cs_id = interner.intern(s);
                                *state = if first_cat == CatCode::Space {
                                    ScannerState::SkipBlanks
                                } else {
                                    ScannerState::MidLine
                                };
                                let span =
                                    SourceSpan::new(*file_id, token_start, *pos as u32, *line);
                                return Some(Token::new(TokenKind::ControlSeq(cs_id), span));
                            }
                        }
                        _ => {
                            *state = ScannerState::MidLine;
                            let span = SourceSpan::new(*file_id, token_start, *pos as u32, *line);
                            return Some(Token::new(TokenKind::Char { ch, cat }, span));
                        }
                    }
                }
                None
            }
        }
    }
}

#[inline]
fn only_spaces_to_eol(rem: &[u8]) -> bool {
    for &b in rem {
        if b == b'\n' || b == b'\r' {
            return true;
        }
        if b != b' ' {
            return false;
        }
    }
    true
}

#[inline]
fn decode_char_with_caret(bytes: &[u8], pos: &mut usize, eqtb: &Eqtb) -> char {
    let mut ch = decode_utf8_char(bytes, pos);
    loop {
        if (ch as u32) < 128
            && eqtb.catcode(ch) == CatCode::Superscript
            && *pos < bytes.len()
            && bytes[*pos] == (ch as u8)
        {
            if *pos + 2 < bytes.len()
                && is_lower_hex(bytes[*pos + 1])
                && is_lower_hex(bytes[*pos + 2])
            {
                let hi = hex_val(bytes[*pos + 1]);
                let lo = hex_val(bytes[*pos + 2]);
                *pos += 3;
                ch = ((hi << 4) | lo) as char;
                continue;
            } else if *pos + 1 < bytes.len() {
                let c = bytes[*pos + 1];
                if c < 128 && c != b'\n' && c != b'\r' {
                    *pos += 2;
                    ch = (c ^ 0x40) as char;
                    continue;
                }
            }
        }
        break;
    }
    ch
}

#[inline]
fn is_lower_hex(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
}

#[inline]
fn hex_val(b: u8) -> u8 {
    match b {
        b'0'..=b'9' => b - b'0',
        b'a'..=b'f' => b - b'a' + 10,
        _ => 0,
    }
}

#[inline]
fn decode_utf8_char(bytes: &[u8], pos: &mut usize) -> char {
    let b0 = bytes[*pos];
    if b0 < 0x80 {
        *pos += 1;
        return b0 as char;
    }
    let rem = &bytes[*pos..];
    let max_len = rem.len().min(4);
    if let Ok(s) = core::str::from_utf8(&rem[..max_len]) {
        if let Some(ch) = s.chars().next() {
            *pos += ch.len_utf8();
            return ch;
        }
    }
    for l in (1..max_len).rev() {
        if let Ok(s) = core::str::from_utf8(&rem[..l]) {
            if let Some(ch) = s.chars().next() {
                *pos += ch.len_utf8();
                return ch;
            }
        }
    }
    *pos += 1;
    char::REPLACEMENT_CHARACTER
}
