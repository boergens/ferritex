//! TeX's ligature and kerning machinery, translated from tex.web:
//!
//! - [`main_loop`]: what `main_control` does with a run of consecutive characters in one
//!   font (§1034–§1040): ligatures (all eight kinds of lig/kern instruction, boundary
//!   characters), font kerns, and the empty discretionary after an explicit hyphen (§1035);
//! - [`Reconstitutor`]: `reconstitute` (§905–§911) and the rebuilding of a hyphenated word with
//!   its discretionaries (§913–§918), e.g. "dif-fi-cult" with an ﬃ that becomes "f-" + "ﬁ".
//!
//! Both work on character codes of one TFM font and produce [`LkNode`]s; the layout engine
//! turns those into [`crate::HItem`]s.

use ferritex_core::{FontKey, FontStyle, Scaled, SourceSpan};
use ferritex_fonts::{FontSystem, LigKernStep, TfmFont};

use crate::boxes::{HItem, LigatureChars};

/// tex.web's `non_char`: no character (and no boundary character).
pub const NON_CHAR: u16 = 256;

/// A font's `\hyphenchar` if it is a character (0..=255), else `None` (tex.web §891). The
/// typewriter fonts have none: LaTeX's `ot1cmtt.fd` sets -1, which the built-in LaTeX layer
/// does not run (plain.tex's `\hyphenchar\tentt=-1` reaches the font itself).
pub fn hyphen_char(font: FontKey, fonts: &FontSystem) -> Option<u8> {
    if font.style == FontStyle::Typewriter {
        return None;
    }
    let slot = fonts.resolve(font).tfm_id;
    if (slot as usize) < fonts.slots().len() {
        u8::try_from(fonts.hyphenchar(slot)).ok()
    } else {
        Some(b'-')
    }
}

/// Turn translated nodes in `font` into horizontal-list items. `src(i)` gives the color and
/// source span of the character a node's `src` index refers to.
pub fn lk_to_hitems(
    nodes: Vec<LkNode>,
    font: FontKey,
    fonts: &FontSystem,
    out: &mut Vec<HItem>,
    src: &dyn Fn(usize) -> (u32, SourceSpan),
) {
    // Track open `HItem::Disc` entries `(out_idx, remaining_lk_nodes, start_out_len)` so
    // expanding a multi-letter non-Unicode ligature (`Th`, `Qu`, `ft`, `tt`) inside a
    // discretionary's `replace_count` window updates `HItem::Disc.replace_count` to the exact
    // number of emitted `HItem`s.
    let mut pending_discs: Vec<(usize, usize, usize)> = Vec::new();

    for node in nodes {
        let mut counting = false;
        for d in &pending_discs {
            if d.1 > 0 {
                counting = true;
                break;
            }
        }
        match node {
            LkNode::Char { code, src: i } => {
                let mut gm = fonts.glyph(font, code);
                if code == b'|' {
                    // `acmart` / `aamas` load `T1` (`LinLibertine*` / `LinBiolinum*`), where `|` is
                    // `/bar` (`0.205em..0.22em`), matching `ferritex-pdf`'s `/bar` glyph mapping rather
                    // than OT1's slot `0x7C` (`\textemdash`, `0.742em`).
                    let tfm_name = fonts.slot_tfm_name(font.tfm_id);
                    if tfm_name.starts_with("Lin") {
                        let w_em = if tfm_name.starts_with("LinLibertineTB") {
                            0.220
                        } else if tfm_name.starts_with("LinBiolinum") {
                            0.210
                        } else {
                            0.205
                        };
                        gm.width = Scaled::from_sp(((font.size_sp.sp() as f64) * w_em).round() as i32);
                        gm.height = Scaled::from_sp(((font.size_sp.sp() as f64) * 0.687).round() as i32);
                        gm.depth = Scaled::from_sp(((font.size_sp.sp() as f64) * 0.231).round() as i32);
                    }
                }
                let (color_rgba, span) = src(i);
                out.push(HItem::Glyph {
                    ch: code as char,
                    tfm_code: code,
                    font,
                    width: gm.width,
                    height: gm.height,
                    depth: gm.depth,
                    color_rgba,
                    span,
                    lig: None,
                });
            }
            LkNode::Lig {
                code,
                chars,
                left_hit,
                right_hit,
            } => {
                let gm = fonts.glyph(font, code);
                let codes: Box<[u8]> = chars.iter().map(|&(c, _)| c).collect();
                if let Some(uch) = try_single_unicode_ligature(&codes, code) {
                    let (color_rgba, mut span) = src(chars.first().map_or(0, |&(_, i)| i));
                    for &(_, i) in chars.iter().skip(1) {
                        span = span.merge(src(i).1);
                    }
                    out.push(HItem::Glyph {
                        ch: uch,
                        tfm_code: code,
                        font,
                        width: gm.width,
                        height: gm.height,
                        depth: gm.depth,
                        color_rgba,
                        span,
                        lig: Some(Box::new(LigatureChars {
                            chars: codes,
                            left_hit,
                            right_hit,
                        })),
                    });
                } else {
                    // Non-Unicode multi-character ligature (`Th`, `Qu`, `ft`, `tt`, etc. in
                    // OpenType-derived TFMs like `LinLibertine*-tlf-ot1`): emit each constituent
                    // character glyph and preserve the exact TFM ligature advance width via a
                    // font kern so no letter is dropped in PDF rendering or text extraction.
                    let mut sum_w = Scaled::ZERO;
                    for &(c, _) in &chars {
                        sum_w += fonts.glyph(font, c).width;
                    }
                    let diff = gm.width - sum_w;
                    for (ci, &(c, src_i)) in chars.iter().enumerate() {
                        let cgm = fonts.glyph(font, c);
                        let (color_rgba, span) = src(src_i);
                        out.push(HItem::Glyph {
                            ch: c as char,
                            tfm_code: c,
                            font,
                            width: cgm.width,
                            height: cgm.height,
                            depth: cgm.depth,
                            color_rgba,
                            span,
                            lig: None,
                        });
                        if ci == 0 && chars.len() > 1 && diff != Scaled::ZERO {
                            out.push(HItem::Kern {
                                width: diff,
                                explicit: false,
                            });
                        }
                    }
                }
            }
            LkNode::Kern(width) => out.push(HItem::Kern {
                width,
                explicit: false,
            }),
            LkNode::Disc {
                pre,
                post,
                replace_count,
            } => {
                let mut pre_items = Vec::with_capacity(pre.len());
                lk_to_hitems(pre, font, fonts, &mut pre_items, src);
                let mut post_items = Vec::with_capacity(post.len());
                lk_to_hitems(post, font, fonts, &mut post_items, src);
                let disc_idx = out.len();
                out.push(HItem::Disc {
                    pre: pre_items,
                    post: post_items,
                    replace_count: 0,
                });
                if replace_count > 0 {
                    pending_discs.push((disc_idx, replace_count, out.len()));
                }
                if counting {
                    for d in &mut pending_discs {
                        // Don't decrement the newly pushed disc for itself.
                        if d.0 != disc_idx && d.1 > 0 {
                            d.1 -= 1;
                            if d.1 == 0 {
                                let emitted = out.len() - d.2;
                                if let HItem::Disc { replace_count: rc, .. } = &mut out[d.0] {
                                    *rc = emitted as u16;
                                }
                            }
                        }
                    }
                    pending_discs.retain(|d| d.1 > 0);
                }
                continue;
            }
        }
        if counting {
            let cur_len = out.len();
            for d in &mut pending_discs {
                if d.1 > 0 {
                    d.1 -= 1;
                    if d.1 == 0 {
                        let emitted = cur_len - d.2;
                        if let HItem::Disc { replace_count: rc, .. } = &mut out[d.0] {
                            *rc = emitted as u16;
                        }
                    }
                }
            }
            pending_discs.retain(|d| d.1 > 0);
        }
    }
    let final_len = out.len();
    for (disc_idx, _, start_len) in pending_discs {
        let emitted = final_len.saturating_sub(start_len);
        if let HItem::Disc { replace_count: rc, .. } = &mut out[disc_idx] {
            *rc = emitted as u16;
        }
    }
}

/// A node of a translated character string. `src` says where a character came from: its
/// index in the input of [`main_loop`], or its position in `hu` for [`Reconstitutor`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LkNode {
    Char {
        code: u8,
        src: usize,
    },
    /// A ligature (tex.web §143): the ligature character and the characters it replaces.
    Lig {
        code: u8,
        chars: Vec<(u8, usize)>,
        left_hit: bool,
        right_hit: bool,
    },
    /// A font kern (subtype `normal`).
    Kern(Scaled),
    /// A discretionary; the `replace_count` nodes after it are its no-break text.
    Disc {
        pre: Vec<LkNode>,
        post: Vec<LkNode>,
        replace_count: usize,
    },
}

/// An entry of TeX's `lig_stack`: the look-ahead character (a char node) or a
/// pseudo-ligature item (§907) with the character it stands for and maybe a char node.
#[derive(Clone, Copy, Debug)]
enum StackItem {
    Char { code: u8, src: usize },
    Pseudo { code: u16, ptr: Option<(u8, usize)> },
}

impl StackItem {
    fn character(&self) -> u16 {
        match *self {
            StackItem::Char { code, .. } => code as u16,
            StackItem::Pseudo { code, .. } => code,
        }
    }
}

/// The labels of the main loop's control flow (§1030, §1034).
#[derive(Clone, Copy, Debug)]
enum Label {
    Wrapup,
    Move,
    Move1,
    Move2,
    Lookahead,
    /// `main_lig_loop` with `cur_l` a character.
    LigLoop,
    /// `main_lig_loop+1` with `main_k = bchar_label`: the left boundary's program.
    BoundaryLigLoop,
    MoveLig,
}

struct MainLoop {
    size: Scaled,
    out: Vec<LkNode>,
    lig_stack: Vec<StackItem>,
    cur_l: u16,
    cur_r: u16,
    cur_q: usize,
    bchar: u16,
    ligature_present: bool,
    lft_hit: bool,
    rt_hit: bool,
    ins_disc: bool,
    hyphen_char: u16,
    unrestricted: bool,
}

impl MainLoop {
    /// `pack_lig` (§1035): the characters after `cur_q` become ligature `cur_l`.
    fn pack_lig(&mut self, rt: bool) {
        let chars: Vec<(u8, usize)> = self
            .out
            .drain(self.cur_q..)
            .filter_map(|n| match n {
                LkNode::Char { code, src } => Some((code, src)),
                _ => None,
            })
            .collect();
        let left_hit = std::mem::take(&mut self.lft_hit);
        let mut right_hit = false;
        if rt && self.lig_stack.is_empty() {
            right_hit = true;
            self.rt_hit = false;
        }
        self.out.push(LkNode::Lig {
            code: self.cur_l as u8,
            chars,
            left_hit,
            right_hit,
        });
        self.ligature_present = false;
    }

    /// `wrapup` (§1035): finish the character or ligature `cur_l`; after an explicit hyphen
    /// (the font's `\hyphenchar`) add an empty discretionary in unrestricted horizontal mode.
    fn wrapup(&mut self, rt: bool) {
        if self.cur_l < NON_CHAR {
            if self.out.len() > self.cur_q {
                if let Some(LkNode::Char { code, .. }) = self.out.last() {
                    if *code as u16 == self.hyphen_char {
                        self.ins_disc = true;
                    }
                }
            }
            if self.ligature_present {
                self.pack_lig(rt);
            }
            if self.ins_disc {
                self.ins_disc = false;
                if self.unrestricted {
                    self.out.push(LkNode::Disc {
                        pre: Vec::new(),
                        post: Vec::new(),
                        replace_count: 0,
                    });
                }
            }
        }
    }
}

/// Typeset `codes` (consecutive characters of one font, as TeX's main loop gets them from
/// `get_next` without anything else in between) the way tex.web §1034–§1040 does. A
/// character the font lacks is left out, as TeX does (§1036, `char_warning`). `hyphen_char`
/// is the font's `\hyphenchar` (`None` when it is negative); `unrestricted` is false inside
/// an `\hbox`, where no discretionary follows an explicit hyphen.
pub fn main_loop(
    tfm: &TfmFont,
    size: Scaled,
    codes: &[u8],
    hyphen_char: Option<u8>,
    unrestricted: bool,
) -> Vec<LkNode> {
    let mut m = MainLoop {
        size,
        out: Vec::with_capacity(codes.len() + 2),
        lig_stack: Vec::with_capacity(4),
        cur_l: NON_CHAR,
        cur_r: NON_CHAR,
        cur_q: 0,
        bchar: tfm.boundary_char(),
        ligature_present: false,
        lft_hit: false,
        rt_hit: false,
        ins_disc: false,
        hyphen_char: hyphen_char.map_or(NON_CHAR, |c| c as u16),
        unrestricted,
    };
    let false_bchar = tfm.false_boundary_char();
    let mut pos = 0usize;
    // Each pass is one entry into the main loop (§1034); a missing character ends it like
    // `goto big_switch`, and the next character starts a new one.
    while pos < codes.len() {
        m.bchar = tfm.boundary_char();
        m.lig_stack.clear();
        m.lig_stack.push(StackItem::Char {
            code: codes[pos],
            src: pos,
        });
        pos += 1;
        m.cur_l = codes[pos - 1] as u16;
        m.cur_q = m.out.len();
        let mut label = if tfm.has_left_boundary_program() {
            // Begin with the cursor after the left boundary.
            m.cur_r = m.cur_l;
            m.cur_l = NON_CHAR;
            Label::BoundaryLigLoop
        } else {
            Label::Move2
        };
        loop {
            match label {
                Label::Wrapup => {
                    m.wrapup(m.rt_hit);
                    label = Label::Move;
                }
                // §1036
                Label::Move => {
                    let Some(top) = m.lig_stack.last() else { break };
                    m.cur_q = m.out.len();
                    m.cur_l = top.character();
                    label = Label::Move1;
                }
                Label::Move1 => {
                    label = match m.lig_stack.last() {
                        Some(StackItem::Pseudo { .. }) => Label::MoveLig,
                        _ => Label::Move2,
                    };
                }
                Label::Move2 => {
                    let Some(StackItem::Char { code, src }) = m.lig_stack.last().copied() else {
                        break;
                    };
                    if m.cur_l >= NON_CHAR || !tfm.char_exists(m.cur_l as u8) {
                        m.lig_stack.clear();
                        break;
                    }
                    m.out.push(LkNode::Char { code, src });
                    m.lig_stack.pop();
                    label = Label::Lookahead;
                }
                // §1038
                Label::Lookahead => {
                    if pos < codes.len() {
                        let c = codes[pos];
                        m.lig_stack.push(StackItem::Char { code: c, src: pos });
                        pos += 1;
                        m.cur_r = c as u16;
                        if m.cur_r == false_bchar {
                            m.cur_r = NON_CHAR; // this prevents spurious ligatures
                        }
                    } else {
                        m.cur_r = m.bchar;
                        m.lig_stack.clear();
                    }
                    label = Label::LigLoop;
                }
                // §1039
                Label::LigLoop | Label::BoundaryLigLoop => {
                    let left = match label {
                        Label::LigLoop => Some(m.cur_l as u8),
                        _ => None,
                    };
                    let Some(step) = tfm.lig_kern_step(left, m.cur_r, m.size) else {
                        label = Label::Wrapup;
                        continue;
                    };
                    // §1040
                    match step {
                        LigKernStep::Kern(k) => {
                            m.wrapup(m.rt_hit);
                            m.out.push(LkNode::Kern(k));
                            label = Label::Move;
                            continue;
                        }
                        LigKernStep::Ligature { op, result_char } => {
                            let rem = result_char as u16;
                            if m.cur_l == NON_CHAR {
                                m.lft_hit = true;
                            } else if m.lig_stack.is_empty() {
                                m.rt_hit = true;
                            }
                            match op {
                                1 | 5 => {
                                    // =:|, =:|>
                                    m.cur_l = rem;
                                    m.ligature_present = true;
                                }
                                2 | 6 => {
                                    // |=:, |=:>
                                    m.cur_r = rem;
                                    match m.lig_stack.last_mut() {
                                        None => {
                                            // The right boundary character is being consumed.
                                            m.lig_stack.push(StackItem::Pseudo {
                                                code: rem,
                                                ptr: None,
                                            });
                                            m.bchar = NON_CHAR;
                                        }
                                        Some(top) => {
                                            *top = match *top {
                                                StackItem::Char { code, src } => {
                                                    StackItem::Pseudo {
                                                        code: rem,
                                                        ptr: Some((code, src)),
                                                    }
                                                }
                                                StackItem::Pseudo { ptr, .. } => {
                                                    StackItem::Pseudo { code: rem, ptr }
                                                }
                                            };
                                        }
                                    }
                                }
                                3 => {
                                    // |=:|
                                    m.cur_r = rem;
                                    m.lig_stack.push(StackItem::Pseudo {
                                        code: rem,
                                        ptr: None,
                                    });
                                }
                                7 | 11 => {
                                    // |=:|>, |=:|>>
                                    m.wrapup(false);
                                    m.cur_q = m.out.len();
                                    m.cur_l = rem;
                                    m.ligature_present = true;
                                }
                                _ => {
                                    // =:
                                    m.cur_l = rem;
                                    m.ligature_present = true;
                                    label = if m.lig_stack.is_empty() {
                                        Label::Wrapup
                                    } else {
                                        Label::Move1
                                    };
                                    continue;
                                }
                            }
                            if op > 4 && op != 7 {
                                label = Label::Wrapup;
                            } else if m.cur_l < NON_CHAR {
                                label = Label::LigLoop;
                            } else {
                                label = Label::BoundaryLigLoop;
                            }
                        }
                    }
                }
                // §1037
                Label::MoveLig => {
                    let Some(StackItem::Pseudo { ptr, .. }) = m.lig_stack.pop() else {
                        break;
                    };
                    if let Some((code, src)) = ptr {
                        m.out.push(LkNode::Char { code, src });
                    }
                    m.ligature_present = true;
                    match m.lig_stack.last() {
                        None if ptr.is_some() => {
                            label = Label::Lookahead;
                            continue;
                        }
                        None => m.cur_r = m.bchar,
                        Some(top) => m.cur_r = top.character(),
                    }
                    label = Label::LigLoop;
                }
            }
        }
    }
    m.out
}

/// State of `reconstitute` and the hyphenation code around it (tex.web §892, §900, §907).
pub struct Reconstitutor<'a> {
    tfm: &'a TfmFont,
    size: Scaled,
    /// `hu[0..=hn]`: the word's characters; `hu[0]` is a preceding character, a ligature
    /// character or 256 for the left boundary (§903).
    pub hu: [u16; 66],
    /// `hyf[j]` odd: a hyphen may go between `hu[j]` and `hu[j+1]`.
    pub hyf: [u8; 66],
    /// §903 `init_list`, `init_lig`, `init_lft`: what `hu[0]` stands for.
    pub init_list: Vec<(u8, usize)>,
    pub init_lig: bool,
    pub init_lft: bool,
    /// The translation made by the last `reconstitute` (TeX's `hold_head` list).
    hold: Vec<LkNode>,
    hyphen_passed: usize,
    // `reconstitute`'s cursor (§907).
    cur_l: u16,
    cur_r: u16,
    cur_rh: u16,
    cur_q: usize,
    lig_stack: Vec<(u16, Option<(u8, usize)>)>,
    ligature_present: bool,
    lft_hit: bool,
    rt_hit: bool,
}

impl<'a> Reconstitutor<'a> {
    pub fn new(tfm: &'a TfmFont, size: Scaled) -> Self {
        Self {
            tfm,
            size,
            hu: [0; 66],
            hyf: [0; 66],
            init_list: Vec::new(),
            init_lig: false,
            init_lft: false,
            hold: Vec::new(),
            hyphen_passed: 0,
            cur_l: NON_CHAR,
            cur_r: NON_CHAR,
            cur_rh: NON_CHAR,
            cur_q: 0,
            lig_stack: Vec::new(),
            ligature_present: false,
            lft_hit: false,
            rt_hit: false,
        }
    }

    /// `set_cur_r` (§908).
    fn set_cur_r(&mut self, j: usize, n: usize, bchar: u16, hchar: u16) {
        self.cur_r = if j < n { self.hu[j + 1] } else { bchar };
        self.cur_rh = if self.hyf[j] % 2 == 1 {
            hchar
        } else {
            NON_CHAR
        };
    }

    /// `wrap_lig` (§910).
    fn wrap_lig(&mut self, rt: bool) {
        if self.ligature_present {
            let chars: Vec<(u8, usize)> = self
                .hold
                .drain(self.cur_q..)
                .filter_map(|n| match n {
                    LkNode::Char { code, src } => Some((code, src)),
                    _ => None,
                })
                .collect();
            let left_hit = std::mem::take(&mut self.lft_hit);
            let mut right_hit = false;
            if rt && self.lig_stack.is_empty() {
                right_hit = true;
                self.rt_hit = false;
            }
            self.hold.push(LkNode::Lig {
                code: self.cur_l as u8,
                chars,
                left_hit,
                right_hit,
            });
            self.ligature_present = false;
        }
    }

    /// `pop_lig_stack` (§910).
    fn pop_lig_stack(&mut self, j: &mut usize, n: usize, bchar: u16, hchar: u16) {
        if let Some((_, Some((code, src)))) = self.lig_stack.pop() {
            // This is a char node for hu[j+1].
            self.hold.push(LkNode::Char { code, src });
            *j += 1;
        }
        match self.lig_stack.last() {
            None => self.set_cur_r(*j, n, bchar, hchar),
            Some(&(code, _)) => self.cur_r = code,
        }
    }

    /// `reconstitute(j, n, bchar, hchar)` (§905–§911): translate a cut prefix of
    /// `hu[j..=n]` into `self.hold` and return its last index `m`. `bchar` is the boundary
    /// character assumed after `hu[n]`, `hchar` the hyphen character tested at odd `hyf`
    /// positions (sets `hyphen_passed`).
    pub fn reconstitute(
        &mut self,
        mut j: usize,
        n: usize,
        mut bchar: u16,
        mut hchar: u16,
    ) -> usize {
        self.hyphen_passed = 0;
        self.hold.clear();
        let mut w = Scaled::ZERO;
        self.ligature_present = false;
        self.lft_hit = false;
        self.rt_hit = false;
        // §908: set up the cursor following position j.
        self.cur_l = self.hu[j];
        self.cur_q = 0;
        if j == 0 {
            self.ligature_present = self.init_lig;
            if self.ligature_present {
                self.lft_hit = self.init_lft;
            }
            let init = self.init_list.clone();
            self.hold.extend(
                init.into_iter()
                    .map(|(code, src)| LkNode::Char { code, src }),
            );
        } else if self.cur_l < NON_CHAR {
            self.hold.push(LkNode::Char {
                code: self.cur_l as u8,
                src: j,
            });
        }
        self.lig_stack.clear();
        self.set_cur_r(j, n, bchar, hchar);
        loop {
            // §909: if there's a ligature or kern at the cursor, update; continue until the
            // cursor moves.
            loop {
                let has_program = if self.cur_l == NON_CHAR {
                    self.tfm.has_left_boundary_program()
                } else {
                    self.tfm.has_lig_kern_program(self.cur_l as u8)
                };
                if !has_program {
                    break;
                }
                let left = (self.cur_l < NON_CHAR).then_some(self.cur_l as u8);
                let test_char = if self.cur_rh < NON_CHAR {
                    self.cur_rh
                } else {
                    self.cur_r
                };
                let Some(step) = self.tfm.lig_kern_step(left, test_char, self.size) else {
                    if self.cur_rh == NON_CHAR {
                        break;
                    }
                    self.cur_rh = NON_CHAR;
                    continue;
                };
                if self.cur_rh < NON_CHAR {
                    // The hyphen would interact with cur_l: note it and look at cur_r.
                    self.hyphen_passed = j;
                    hchar = NON_CHAR;
                    self.cur_rh = NON_CHAR;
                    continue;
                }
                if hchar < NON_CHAR && self.hyf[j] % 2 == 1 {
                    self.hyphen_passed = j;
                    hchar = NON_CHAR;
                }
                let (op, rem) = match step {
                    LigKernStep::Kern(k) => {
                        w = k;
                        break;
                    }
                    LigKernStep::Ligature { op, result_char } => (op, result_char as u16),
                };
                // §911: carry out a ligature replacement.
                if self.cur_l == NON_CHAR {
                    self.lft_hit = true;
                }
                if j == n && self.lig_stack.is_empty() {
                    self.rt_hit = true;
                }
                match op {
                    1 | 5 => {
                        self.cur_l = rem;
                        self.ligature_present = true;
                    }
                    2 | 6 => {
                        self.cur_r = rem;
                        if let Some(top) = self.lig_stack.last_mut() {
                            top.0 = rem;
                        } else {
                            let ptr = if j == n {
                                bchar = NON_CHAR;
                                None
                            } else {
                                Some((self.hu[j + 1] as u8, j + 1))
                            };
                            self.lig_stack.push((rem, ptr));
                        }
                    }
                    3 => {
                        self.cur_r = rem;
                        self.lig_stack.push((rem, None));
                    }
                    7 | 11 => {
                        self.wrap_lig(false);
                        self.cur_q = self.hold.len();
                        self.cur_l = rem;
                        self.ligature_present = true;
                    }
                    _ => {
                        self.cur_l = rem;
                        self.ligature_present = true;
                        if !self.lig_stack.is_empty() {
                            self.pop_lig_stack(&mut j, n, bchar, hchar);
                        } else if j == n {
                            break;
                        } else {
                            let c = self.cur_r;
                            self.hold.push(LkNode::Char {
                                code: c as u8,
                                src: j + 1,
                            });
                            j += 1;
                            self.set_cur_r(j, n, bchar, hchar);
                        }
                    }
                }
                if op > 4 && op != 7 {
                    break;
                }
            }
            // §910: append a ligature and/or kern to the translation.
            self.wrap_lig(self.rt_hit);
            if w != Scaled::ZERO {
                self.hold.push(LkNode::Kern(w));
                w = Scaled::ZERO;
            }
            if let Some(&(code, _)) = self.lig_stack.last() {
                self.cur_q = self.hold.len();
                self.cur_l = code;
                self.ligature_present = true;
                self.pop_lig_stack(&mut j, n, bchar, hchar);
                continue;
            }
            break;
        }
        j
    }

    /// Rebuild `hu[j..=hn]` with discretionary hyphens at the odd `hyf` positions
    /// (tex.web §913–§918); `j` is 0 when `hu[0]` belongs to the reconstruction, else 1.
    /// `bchar` is the boundary character after the word (`hyf_bchar`).
    pub fn hyphenate_word(
        &mut self,
        mut j: usize,
        hn: usize,
        bchar: u16,
        hyf_char: u8,
    ) -> Vec<LkNode> {
        let font_bchar = self.tfm.boundary_char();
        let has_hyphen = self.tfm.char_exists(hyf_char);
        let mut main: Vec<LkNode> = Vec::new();
        loop {
            let mut l = j;
            j = self.reconstitute(j, hn, bchar, hyf_char as u16) + 1;
            if self.hyphen_passed == 0 {
                main.append(&mut self.hold);
                if self.hyf[j - 1] % 2 == 1 {
                    l = j;
                    self.hyphen_passed = j - 1;
                }
            }
            if self.hyphen_passed > 0 {
                // §914: a discretionary as an alternative to the unhyphenated word; develop
                // both branches until they become equivalent.
                loop {
                    let mut replace = std::mem::take(&mut self.hold);
                    let mut i = self.hyphen_passed;
                    self.hyf[i] = 0;
                    // §915: hu[l..=i] and a hyphen into the pre-break list.
                    let mut pre = Vec::new();
                    let mut saved = 0u16;
                    if has_hyphen {
                        i += 1;
                        saved = self.hu[i];
                        self.hu[i] = hyf_char as u16;
                    }
                    while l <= i {
                        l = self.reconstitute(l, i, font_bchar, NON_CHAR) + 1;
                        pre.append(&mut self.hold);
                    }
                    if has_hyphen {
                        self.hu[i] = saved;
                        l = i;
                        i -= 1;
                    }
                    let _ = i;
                    // §916: hu[i+1..] into the post-break list, and to the no-break text,
                    // until synchronization has been achieved.
                    let mut post = Vec::new();
                    let mut c_loc = 0usize;
                    let mut c = 0u16;
                    if self.tfm.has_left_boundary_program() {
                        // Put the left boundary at the beginning of the new line.
                        l -= 1;
                        c = self.hu[l];
                        c_loc = l;
                        self.hu[l] = NON_CHAR;
                    }
                    while l < j {
                        loop {
                            l = self.reconstitute(l, hn, bchar, NON_CHAR) + 1;
                            if c_loc > 0 {
                                self.hu[c_loc] = c;
                                c_loc = 0;
                            }
                            post.append(&mut self.hold);
                            if l >= j {
                                break;
                            }
                        }
                        while l > j {
                            // §917
                            j = self.reconstitute(j, hn, bchar, NON_CHAR) + 1;
                            replace.append(&mut self.hold);
                        }
                    }
                    // §918: a replace count over 127 drops the discretionary.
                    let r_count = replace.len();
                    if r_count <= 127 {
                        main.push(LkNode::Disc {
                            pre,
                            post,
                            replace_count: r_count,
                        });
                    }
                    main.append(&mut replace);
                    self.hyphen_passed = j - 1;
                    self.hold.clear();
                    if self.hyf[j - 1] % 2 == 0 {
                        break;
                    }
                }
            }
            if j > hn {
                break;
            }
        }
        main
    }
}

/// The Unicode character for a ligature made of `chars` (character codes, ASCII in the text
/// fonts Ferritex sets) whose ligature character is `code`: the presentation forms for the f
/// ligatures, curly quotes for `` and '', dashes for -- and ---, and so on. Text extraction
/// maps the f ligatures back to their letters (the PDF's ToUnicode).
fn try_single_unicode_ligature(chars: &[u8], code: u8) -> Option<char> {
    Some(match chars {
        b"ff" => '\u{FB00}',
        b"fi" => '\u{FB01}',
        b"fl" => '\u{FB02}',
        b"ffi" => '\u{FB03}',
        b"ffl" => '\u{FB04}',
        b"``" => '\u{201C}',
        b"''" => '\u{201D}',
        b",," => '\u{201E}',
        b"!`" => '\u{00A1}',
        b"?`" => '\u{00BF}',
        b"--" => '\u{2013}',
        b"---" => '\u{2014}',
        b"<<" => '\u{00AB}',
        b">>" => '\u{00BB}',
        _ if chars.len() <= 1 => match code {
            0x0B => '\u{FB00}',
            0x0C => '\u{FB01}',
            0x0D => '\u{FB02}',
            0x0E => '\u{FB03}',
            0x0F => '\u{FB04}',
            0x7B => '\u{2013}',
            0x7C => '\u{2014}',
            0x5C => '\u{201C}',
            0x22 => '\u{201D}',
            0x21..=0x7E => code as char,
            _ => return None,
        },
        _ => return None,
    })
}

pub fn ligature_unicode(chars: &[u8], code: u8) -> char {
    match chars {
        b"ff" => '\u{FB00}',
        b"fi" => '\u{FB01}',
        b"fl" => '\u{FB02}',
        b"ffi" => '\u{FB03}',
        b"ffl" => '\u{FB04}',
        b"``" => '\u{201C}',
        b"''" => '\u{201D}',
        b",," => '\u{201E}',
        b"!`" => '\u{00A1}',
        b"?`" => '\u{00BF}',
        b"--" => '\u{2013}',
        b"---" => '\u{2014}',
        b"<<" => '\u{00AB}',
        b">>" => '\u{00BB}',
        _ => match code {
            // OT1 (Computer Modern text) positions of the ligature characters.
            0x0B => '\u{FB00}',
            0x0C => '\u{FB01}',
            0x0D => '\u{FB02}',
            0x0E => '\u{FB03}',
            0x0F => '\u{FB04}',
            0x7B => '\u{2013}',
            0x7C => '\u{2014}',
            0x5C => '\u{201C}',
            0x22 => '\u{201D}',
            0x21..=0x7E => code as char,
            _ => chars.first().map_or('?', |&c| c as char),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_core::{FontKey, FontStyle};
    use ferritex_fonts::FontSystem;
    use ferritex_vfs::native::NativeVfs;

    fn cmr10() -> (FontSystem, FontKey) {
        let vfs = NativeVfs::new(".");
        let fs = FontSystem::load_from_vfs(&vfs);
        assert!(fs.loaded_real_tfms > 0, "needs TeX Live's cmr10.tfm");
        (
            fs,
            FontKey::styled(FontStyle::Roman, Scaled::from_pt_int(10)),
        )
    }

    /// Render nodes compactly: ligatures as `[code:chars]`, kerns as `<k>`, discretionaries
    /// as `{pre|post|n}`.
    fn show(nodes: &[LkNode]) -> String {
        let mut s = String::new();
        for n in nodes {
            match n {
                LkNode::Char { code, .. } => s.push(*code as char),
                LkNode::Lig { code, chars, .. } => {
                    let cs: String = chars.iter().map(|&(c, _)| c as char).collect();
                    s.push_str(&format!("[{code:02x}:{cs}]"));
                }
                LkNode::Kern(_) => s.push_str("<k>"),
                LkNode::Disc {
                    pre,
                    post,
                    replace_count,
                } => {
                    s.push_str(&format!("{{{}|{}|{replace_count}}}", show(pre), show(post)));
                }
            }
        }
        s
    }

    #[test]
    fn main_loop_forms_cmr_ligatures_and_kerns() {
        let (fs, key) = cmr10();
        let tfm = fs.tfm_for_key(key);
        let run = |s: &str, unrestricted| {
            show(&main_loop(
                tfm,
                key.size_sp,
                s.as_bytes(),
                Some(b'-'),
                unrestricted,
            ))
        };
        // Expected node lists are pdfTeX's (`\showbox` of `\hbox{office affluent ...}`).
        assert_eq!(run("office", true), "o[0e:ffi]ce");
        assert_eq!(run("affluent", true), "a[0f:ffl]uen<k>t");
        assert_eq!(run("fifty", true), "[0c:fi]ft<k>y");
        assert_eq!(run("flow", true), "[0d:fl]o<k>w");
        assert_eq!(run("AV", true), "A<k>V");
        assert_eq!(run("``q''", true), "[5c:``]q[22:'']");
        assert_eq!(run("!`?`", true), "[3c:!`][3e:?`]");
        // An explicit hyphen, en dash or em dash is followed by an empty discretionary,
        // but not in an \hbox (restricted horizontal mode).
        assert_eq!(run("a-b", true), "a-{||0}b");
        assert_eq!(run("1--2", true), "1[7b:--]{||0}2");
        assert_eq!(run("a---b", true), "a[7c:---]{||0}b");
        assert_eq!(run("a--b", false), "a[7b:--]b");
        // `f'` kerns after the ligature check fails.
        assert_eq!(run("f'", true), "f<k>'");
    }

    #[test]
    fn reconstitution_of_difficult_matches_tex() {
        // The TeXbook's example: "dif-fi-cult" has an ffi ligature that a hyphen splits.
        // pdfTeX's \showbox of the hyphenated word: d, i, \discretionary replacing 1 (pre
        // f -, post ﬁ), ﬃ, \discretionary (pre -), c, u, l, t.
        let (fs, key) = cmr10();
        let tfm = fs.tfm_for_key(key);
        let mut r = Reconstitutor::new(tfm, key.size_sp);
        let word = b"difficult";
        for (k, &c) in word.iter().enumerate() {
            r.hu[k + 1] = c as u16;
        }
        r.hyf[3] = 1; // dif-ficult
        r.hyf[5] = 1; // diffi-cult
        let nodes = r.hyphenate_word(1, word.len(), NON_CHAR, b'-');
        assert_eq!(show(&nodes), "di{f-|[0c:fi]|1}[0e:ffi]{-||0}cult");
    }

    #[test]
    fn reconstitution_of_office() {
        let (fs, key) = cmr10();
        let tfm = fs.tfm_for_key(key);
        let mut r = Reconstitutor::new(tfm, key.size_sp);
        for (k, &c) in b"office".iter().enumerate() {
            r.hu[k + 1] = c as u16;
        }
        r.hyf[2] = 1; // of-fice
        let nodes = r.hyphenate_word(1, 6, NON_CHAR, b'-');
        assert_eq!(show(&nodes), "o{f-|[0c:fi]|1}[0e:ffi]ce");
    }

    #[test]
    fn ligature_unicode_forms() {
        assert_eq!(ligature_unicode(b"ffi", 0x0E), '\u{FB03}');
        assert_eq!(ligature_unicode(b"``", 0x5C), '\u{201C}');
        assert_eq!(ligature_unicode(b"!`", 0x0E), '\u{00A1}'); // cmtt's slot for ¡
        assert_eq!(ligature_unicode(b"--", 0x7B), '\u{2013}');
    }
}
