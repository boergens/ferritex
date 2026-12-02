//! Text inside formulas (`\text`, `\mbox`, `\hbox`): an hbox of characters of a text font with
//! the font's ligatures and kerns, and interword glue for spaces.

use ferritex_core::math_glyphs::raw_glyph_unicode;
use ferritex_core::{FontKey, FontStyle, Scaled};
use ferritex_fonts::ResolvedLigKern;
use ferritex_vm::math_ast::MathText;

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
    // Index in `list` of the previous character of the current word.
    let mut prev: Option<usize> = None;
    for ch in t.text.chars() {
        if ch == ' ' {
            if !matches!(list.last(), Some(Node::Glue(_))) {
                list.push(Node::Glue(fonts.space_glue(key)));
            }
            prev = None;
            continue;
        }
        let Some(code) = ot1_code(ch).filter(|&c| tfm.char_exists(c)) else {
            // A character the font lacks: drawn by the PDF writer's fallback fonts with the
            // font's question-mark width.
            let mut c = char_node(fonts, key, b'?', ctx.span);
            c.text = ch;
            list.push(Node::Char(c));
            prev = None;
            continue;
        };
        if let Some(pi) = prev {
            let Node::Char(pc) = list[pi] else { unreachable!() };
            match tfm.lig_kern(pc.code, code, key.size_sp) {
                Some(ResolvedLigKern::Ligature {
                    result_char,
                    keep_left: false,
                    keep_right: false,
                }) if tfm.char_exists(result_char) => {
                    let mut lig = char_node(fonts, key, result_char, ctx.span);
                    lig.text = if key.style == FontStyle::Typewriter {
                        ch
                    } else {
                        raw_glyph_unicode(FontStyle::Roman, result_char)
                    };
                    list[pi] = Node::Char(lig);
                    continue;
                }
                Some(ResolvedLigKern::Kern(k)) => list.push(Node::Kern(k)),
                _ => {}
            }
        }
        let mut c = char_node(fonts, key, code, ctx.span);
        c.text = ch;
        list.push(Node::Char(c));
        prev = Some(list.len() - 1);
    }
    let mut b = hpack(list);
    b.shift = Scaled::ZERO;
    b
}
