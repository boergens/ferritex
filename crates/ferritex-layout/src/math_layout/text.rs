//! Text inside formulas (`\text`, `\mbox`, `\hbox`) and equation numbers: an hbox of
//! characters of a text font with TeX's full ligature and kern program (`ligkern::main_loop`),
//! and interword glue for spaces.

use ferritex_core::{FontKey, FontStyle, Scaled};
use ferritex_vm::math_ast::MathText;

use crate::ligkern::{self, LkNode};

use super::mlist::{size_of, MathCtx};
use super::nodes::{char_node, hpack, Node, PBox};

/// OT1 code of a character in a text font (`None`: not in the encoding).
fn ot1_code(ch: char) -> Option<u8> {
    Some(match ch {
        '!' | '#'..='&' | '('..=';' | '=' | '?'..='[' | ']' | 'a'..='z' => ch as u8,
        '\'' | '’' => b'\'',
        '‘' | '`' => b'`',
        '“' => 0x5C,
        '”' | '"' => 0x22,
        '–' => 0x7B,
        '—' => 0x7C,
        '¡' => 0x3C,
        '¿' => 0x3E,
        'ß' => 0x19,
        'æ' => 0x1A,
        'œ' => 0x1B,
        'ø' => 0x1C,
        'Æ' => 0x1D,
        'Œ' => 0x1E,
        'Ø' => 0x1F,
        'ı' => 0x10,
        _ => return None,
    })
}

/// The hbox for `t` in math style `style`.
pub(crate) fn text_box(ctx: &MathCtx<'_>, t: &MathText, style: u8) -> PBox {
    let fonts = ctx.fonts;
    let size = if t.scales_with_style {
        ctx.env.sizes[size_of(style)]
    } else {
        t.font.size_sp
    };
    let key: FontKey = fonts.resolve(FontKey {
        size_sp: size,
        ..t.font
    });
    let tfm = fonts.tfm_for_key(key);
    let mut list: Vec<Node> = Vec::with_capacity(t.text.len() + 2);
    let mut run_codes: Vec<u8> = Vec::new();
    let mut run_chars: Vec<char> = Vec::new();

    let flush_run = |run_codes: &mut Vec<u8>, run_chars: &mut Vec<char>, list: &mut Vec<Node>| {
        if run_codes.is_empty() {
            return;
        }
        let nodes = ligkern::main_loop(
            tfm,
            key.size_sp,
            run_codes,
            ligkern::hyphen_char(key, fonts),
            false,
        );
        for n in nodes {
            match n {
                LkNode::Char { code, src } => {
                    let mut c = char_node(fonts, key, code, ctx.span);
                    c.text = run_chars.get(src).copied().unwrap_or(code as char);
                    list.push(Node::Char(c));
                }
                LkNode::Lig { code, chars, .. } => {
                    let orig: Vec<u8> = chars.iter().map(|&(b, _)| b).collect();
                    let mut lig = char_node(fonts, key, code, ctx.span);
                    lig.text = if key.style == FontStyle::Typewriter {
                        code as char
                    } else {
                        ligkern::ligature_unicode(&orig, code)
                    };
                    list.push(Node::Char(lig));
                }
                LkNode::Kern(k) => list.push(Node::Kern(k)),
                LkNode::Disc { .. } => {}
            }
        }
        run_codes.clear();
        run_chars.clear();
    };

    for ch in t.text.chars() {
        if ch == ' ' {
            flush_run(&mut run_codes, &mut run_chars, &mut list);
            if !matches!(list.last(), Some(Node::Glue(_))) {
                list.push(Node::Glue(fonts.space_glue(key)));
            }
            continue;
        }
        let Some(code) = ot1_code(ch).filter(|&c| tfm.char_exists(c)) else {
            flush_run(&mut run_codes, &mut run_chars, &mut list);
            let base_slot = match ch {
                'À'..='Å' => b'A',
                'Ç' => b'C',
                'È'..='Ë' => b'E',
                'Ì'..='Ï' => b'I',
                'Ñ' => b'N',
                'Ò'..='Ö' => b'O',
                'Ù'..='Ü' => b'U',
                'Ý' => b'Y',
                'à'..='å' => b'a',
                'ç' => b'c',
                'è'..='ë' => b'e',
                'ì'..='ï' => b'i',
                'ñ' => b'n',
                'ò'..='ö' => b'o',
                'ù'..='ü' => b'u',
                'ý' | 'ÿ' => b'y',
                _ => b'?',
            };
            let mut c = char_node(fonts, key, base_slot, ctx.span);
            c.text = ch;
            list.push(Node::Char(c));
            continue;
        };
        run_codes.push(code);
        run_chars.push(ch);
    }
    flush_run(&mut run_codes, &mut run_chars, &mut list);

    let mut b = hpack(list);
    b.shift = Scaled::ZERO;
    b
}
