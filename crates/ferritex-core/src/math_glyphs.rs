//! Glyphs addressed by TFM character code.
//!
//! Math typesetting picks characters by font and code (a `\mathchar`, a `\delimiter` variant,
//! an extensible piece), and many of them have no Unicode character of their own (the four
//! sizes of a cmex parenthesis, the top of an extensible brace). A glyph run carries such a
//! character as a code point in Supplementary Private Use Area-A, `U+F0000 + code`; the PDF
//! writer draws the glyph at that code of the run's font, and previews map it back to a
//! readable character with [`raw_glyph_unicode`].

use crate::FontStyle;

/// First code point of the raw-glyph range.
pub const RAW_GLYPH_BASE: u32 = 0xF0000;

/// The character standing for TFM code `code` of a run's font.
#[inline]
pub fn raw_glyph_char(code: u8) -> char {
    // U+F0000..U+F00FF are valid scalar values.
    char::from_u32(RAW_GLYPH_BASE + code as u32).unwrap_or('\u{FFFD}')
}

/// The TFM code a raw-glyph character stands for, if `ch` is one.
#[inline]
pub fn raw_glyph_code(ch: char) -> Option<u8> {
    let c = ch as u32;
    (RAW_GLYPH_BASE..RAW_GLYPH_BASE + 256)
        .contains(&c)
        .then(|| (c - RAW_GLYPH_BASE) as u8)
}

/// A readable character for code `code` of a Computer Modern font of style `style` (OT1 for
/// text fonts, OML for math italic, OMS for the symbol font, OMX for the extension font), for
/// previews and plain-text output. The extension font's sizes all map to the base symbol.
pub fn raw_glyph_unicode(style: FontStyle, code: u8) -> char {
    let table: &[char; 128] = match style {
        FontStyle::MathItalic => &OML,
        FontStyle::MathSymbol => &OMS,
        FontStyle::MathExtension => &OMX,
        _ => &OT1,
    };
    table.get(code as usize).copied().unwrap_or('\u{FFFD}')
}

const OT1: [char; 128] = [
    'Γ', 'Δ', 'Θ', 'Λ', 'Ξ', 'Π', 'Σ', 'Υ', 'Φ', 'Ψ', 'Ω', 'ﬀ', 'ﬁ', 'ﬂ', 'ﬃ', 'ﬄ', //
    'ı', 'ȷ', '`', '´', 'ˇ', '˘', '¯', '˚', '¸', 'ß', 'æ', 'œ', 'ø', 'Æ', 'Œ', 'Ø', //
    ' ', '!', '”', '#', '$', '%', '&', '’', '(', ')', '*', '+', ',', '-', '.', '/', //
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', ':', ';', '¡', '=', '¿', '?', //
    '@', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', //
    'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '[', '“', ']', 'ˆ', '˙', //
    '‘', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', //
    'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', '–', '—', '˝', '˜', '¨', //
];

const OML: [char; 128] = [
    'Γ', 'Δ', 'Θ', 'Λ', 'Ξ', 'Π', 'Σ', 'Υ', 'Φ', 'Ψ', 'Ω', 'α', 'β', 'γ', 'δ', 'ϵ', //
    'ζ', 'η', 'θ', 'ι', 'κ', 'λ', 'μ', 'ν', 'ξ', 'π', 'ρ', 'σ', 'τ', 'υ', 'ϕ', 'χ', //
    'ψ', 'ω', 'ε', 'ϑ', 'ϖ', 'ϱ', 'ς', 'φ', '↼', '↽', '⇀', '⇁', '⊂', '⊃', '▹', '◃', //
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '.', ',', '<', '/', '>', '⋆', //
    '∂', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', //
    'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '♭', '♮', '♯', '⌣', '⌢', //
    'ℓ', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', //
    'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', 'ı', 'ȷ', '℘', '→', '⁀', //
];

const OMS: [char; 128] = [
    '−', '·', '×', '∗', '÷', '⋄', '±', '∓', '⊕', '⊖', '⊗', '⊘', '⊙', '◯', '∘', '•', //
    '≍', '≡', '⊆', '⊇', '≤', '≥', '⪯', '⪰', '∼', '≈', '⊂', '⊃', '≪', '≫', '≺', '≻', //
    '←', '→', '↑', '↓', '↔', '↗', '↘', '≃', '⇐', '⇒', '⇑', '⇓', '⇔', '↖', '↙', '∝', //
    '′', '∞', '∈', '∋', '△', '▽', '/', '↦', '∀', '∃', '¬', '∅', 'ℜ', 'ℑ', '⊤', '⊥', //
    'ℵ', '𝒜', 'ℬ', '𝒞', '𝒟', 'ℰ', 'ℱ', '𝒢', 'ℋ', 'ℐ', '𝒥', '𝒦', 'ℒ', 'ℳ', '𝒩', '𝒪', //
    '𝒫', '𝒬', 'ℛ', '𝒮', '𝒯', '𝒰', '𝒱', '𝒲', '𝒳', '𝒴', '𝒵', '∪', '∩', '⊎', '∧', '∨', //
    '⊢', '⊣', '⌊', '⌋', '⌈', '⌉', '{', '}', '⟨', '⟩', '|', '‖', '↕', '⇕', '\\', '≀', //
    '√', '∐', '∇', '∫', '⊔', '⊓', '⊑', '⊒', '§', '†', '‡', '¶', '♣', '♢', '♡', '♠', //
];

const OMX: [char; 128] = [
    '(', ')', '[', ']', '⌊', '⌋', '⌈', '⌉', '{', '}', '⟨', '⟩', '|', '‖', '/', '\\', //
    '(', ')', '(', ')', '[', ']', '⌊', '⌋', '⌈', '⌉', '{', '}', '⟨', '⟩', '/', '\\', //
    '(', ')', '[', ']', '⌊', '⌋', '⌈', '⌉', '{', '}', '⟨', '⟩', '/', '\\', '/', '\\', //
    '⎛', '⎞', '⎡', '⎤', '⎣', '⎦', '⎢', '⎥', '⎧', '⎫', '⎩', '⎭', '⎨', '⎬', '⎪', '⏐', //
    '⎝', '⎠', '⎜', '⎟', '⟨', '⟩', '⊔', '⊔', '∮', '∮', '⊙', '⊙', '⊕', '⊕', '⊗', '⊗', //
    '∑', '∏', '∫', '⋃', '⋂', '⊎', '⋀', '⋁', '∑', '∏', '∫', '⋃', '⋂', '⊎', '⋀', '⋁', //
    '∐', '∐', '^', '^', '^', '~', '~', '~', '[', ']', '⌊', '⌋', '⌈', '⌉', '{', '}', //
    '√', '√', '√', '√', '√', '⎷', '⏐', '┌', '↑', '↓', '︷', '︸', '︷', '︸', '⇑', '⇓', //
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_glyphs_round_trip() {
        for code in 0..=255u8 {
            assert_eq!(raw_glyph_code(raw_glyph_char(code)), Some(code));
        }
        assert_eq!(raw_glyph_code('a'), None);
        assert_eq!(raw_glyph_unicode(FontStyle::MathExtension, 0x50), '∑');
        assert_eq!(raw_glyph_unicode(FontStyle::MathItalic, 0x0B), 'α');
        assert_eq!(raw_glyph_unicode(FontStyle::MathSymbol, 0x00), '−');
        assert_eq!(raw_glyph_unicode(FontStyle::Roman, 0x7B), '–');
    }
}
