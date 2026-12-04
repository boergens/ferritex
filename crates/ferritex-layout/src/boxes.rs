use std::sync::Arc;

use ferritex_core::eqtb::Token;
use ferritex_core::{FontKey, GlueSpec, ImageCrop, LinkTarget, OutlineEntry, Scaled, SourceSpan, VectorOp};

/// Positioned visual or interactive primitive inside a `LayoutBox` or `ShippedPage`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LayoutElement {
    GlyphRun {
        x: Scaled,
        baseline_y: Scaled,
        text: String,
        font: FontKey,
        width: Scaled,
        color_rgba: u32,
        span: SourceSpan,
    },
    Rule {
        x: Scaled,
        top_y: Scaled,
        width: Scaled,
        height: Scaled,
        color_rgba: u32,
        span: SourceSpan,
    },
    Image {
        x: Scaled,
        top_y: Scaled,
        width: Scaled,
        height: Scaled,
        asset_path: String,
        page_num: u32,
        angle_milli_deg: i32,
        crop: Option<ImageCrop>,
        span: SourceSpan,
    },
    VectorGraphic {
        x: Scaled,
        top_y: Scaled,
        width: Scaled,
        height: Scaled,
        ops: Vec<VectorOp>,
        span: SourceSpan,
    },
    LinkAnnotation {
        x: Scaled,
        top_y: Scaled,
        width: Scaled,
        height: Scaled,
        target: LinkTarget,
        border_rgba: Option<u32>,
        span: SourceSpan,
    },
    Destination {
        name: String,
        x: Scaled,
        top_y: Scaled,
    },
    /// A non-immediate `\write` (a whatsit, tex.web §1341): executed when the page that
    /// contains it is shipped out (§1366 `write_out`), then removed. TeX mode only.
    Write {
        stream: i32,
        toks: Arc<Vec<Token>>,
    },
}

/// Self-contained inline or display box.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct LayoutBox {
    pub width: Scaled,
    pub height: Scaled,
    pub depth: Scaled,
    pub elements: Vec<LayoutElement>,
    pub span: SourceSpan,
}

/// The characters a ligature was made from (tex.web §143 `lig_ptr`) and whether it was formed
/// with the left or right boundary character (its `subtype`, used when hyphenating, §898).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LigatureChars {
    /// Character codes in the ligature's font.
    pub chars: Box<[u8]>,
    pub left_hit: bool,
    pub right_hit: bool,
}

/// Horizontal list item fed into the Knuth–Plass paragraph breaker.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum HItem {
    /// A character, or a ligature (tex.web §143) when `lig` is set: then `tfm_code` is the
    /// ligature character, `ch` its Unicode form (U+FB01 for `fi`, “ for ``), and `lig` the
    /// original characters, which hyphenation works on.
    Glyph {
        ch: char,
        tfm_code: u8,
        font: FontKey,
        width: Scaled,
        height: Scaled,
        depth: Scaled,
        color_rgba: u32,
        span: SourceSpan,
        lig: Option<Box<LigatureChars>>,
    },
    Box(LayoutBox),
    /// A kern; `explicit` for `\kern`, `\/` and kerns the layout adds itself, not for the
    /// font kerns of the lig/kern program (TeX's `subtype` `explicit` vs `normal`, §155).
    Kern {
        width: Scaled,
        explicit: bool,
    },
    Glue {
        spec: GlueSpec,
        span: SourceSpan,
    },
    Penalty {
        penalty: i32,
    },
    /// A discretionary (tex.web §145): a line broken here ends with `pre` and the next one
    /// starts with `post`; the `replace_count` items that follow it are left out then.
    Disc {
        pre: Vec<HItem>,
        post: Vec<HItem>,
        replace_count: u16,
    },
    /// Mid-paragraph `\vspace` (`\vadjust` in TeX): injected immediately below the broken line.
    VAdjust {
        glue: GlueSpec,
        star: bool,
        span: SourceSpan,
    },
    /// Mid-paragraph `\insert\footins` (tex.web §140, §888): migrates to the broken line's
    /// footnotes so only footnotes whose anchor line lands on a column/page ship with it.
    InsertFootnotes(Vec<BrokenLine>),
    /// A whatsit (`LayoutElement::Write`): no size, not a breakpoint, kept in its line.
    Whatsit(LayoutElement),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BrokenLine {
    pub width: Scaled,
    pub height: Scaled,
    pub depth: Scaled,
    pub left_offset: Scaled,
    pub elements: Vec<LayoutElement>,
    pub vadjusts: Vec<(GlueSpec, bool, SourceSpan)>,
    pub footnotes: Vec<BrokenLine>,
    pub span: SourceSpan,
}

/// Vertical list item accumulated by the Page Builder before `\shipout`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum VItem {
    Line(BrokenLine),
    Glue {
        spec: GlueSpec,
        discardable: bool,
        span: SourceSpan,
    },
    Rule {
        width: Scaled,
        height: Scaled,
        left_offset: Scaled,
        color_rgba: u32,
        span: SourceSpan,
    },
    Penalty(i32),
    /// A whatsit node (`LayoutElement::Write`): no size; it precedes a break (tex.web §148).
    Whatsit(LayoutElement),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum FloatPlacement {
    #[default]
    Top,
    Here,
    Bottom,
    Page,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeferredFloat {
    pub placement: FloatPlacement,
    pub bang: bool,
    pub allows_page: bool,
    pub spanning: bool,
    pub seq: u32,
    pub vitems: Vec<VItem>,
    pub natural_height: Scaled,
}

/// Complete carryover state of the Page Builder across a `\shipout` boundary,
/// including bottom-of-page `\insert\footins` footnotes, two-column buffers, and deferred floats.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct PageCarryover {
    pub pending_vitems: Vec<VItem>,
    pub pending_footnotes: Vec<BrokenLine>,
    pub footnote_height: Scaled,
    pub natural_height: Scaled,
    pub total_stretch: Scaled,
    pub total_shrink: Scaled,
    pub prev_depth: Scaled,
    pub has_boxes_on_page: bool,
    pub centering: bool,
    pub left_margin_extra: Scaled,
    pub right_margin_extra: Scaled,
    pub suppress_next_indent: bool,
    /// Horizontal mode resumed after a display (tex.web §1200) with nothing added yet: a
    /// display here starts without a paragraph line (§1145), `\par` ends the empty paragraph.
    pub resumed_after_display: bool,
    /// Two-column state (`0` = left/single column, `1` = right column while `col1_*` holds left column).
    pub active_column: u8,
    pub col1_vitems: Vec<VItem>,
    pub col1_footnotes: Vec<BrokenLine>,
    pub col1_footnote_height: Scaled,
    /// Full-width header / spanning `figure*`/`table*` vitems placed across the top of the current page.
    pub top_spanning_vitems: Vec<VItem>,
    pub top_spanning_height: Scaled,
    /// Single-column top/bottom float queues and full-width spanning float queue (`\@dblfp`).
    pub pending_top_floats: Vec<DeferredFloat>,
    pub pending_bottom_floats: Vec<DeferredFloat>,
    pub deferred_bottom_floats: Vec<DeferredFloat>,
    pub pending_spanning_floats: Vec<DeferredFloat>,
    /// Natural height and item prefix length of `[t]` floats already placed at the top of the active column.
    pub col_top_float_height: Scaled,
    pub col_top_float_items_len: usize,
    /// Whether `\maketitle` has already been emitted (for classes where `abstract` precedes `\maketitle`).
    pub maketitle_seen: bool,
    /// Author affiliation/address lines deferred to `\end{document}` (`amsart.cls` `\enddoc@text`).
    pub deferred_end_addresses: Vec<String>,
    /// TeX's current page while TeX's own page builder is used (`engine/tex_output.rs`).
    pub tex_page: TexPage,
}

/// The current page of TeX's page builder (tex.web §980-987) and the output routine's state.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct TexPage {
    /// The main vertical list has been set up for TeX mode (`\prevdepth` = ignore_depth).
    pub initialized: bool,
    /// The page so far (`page_head` list).
    pub items: Vec<VItem>,
    /// `page_contents`: 0 empty, 1 inserts only, 2 box there.
    pub contents: u8,
    pub goal: Scaled,
    pub max_depth: Scaled,
    pub total: Scaled,
    pub depth: Scaled,
    /// `page_so_far` stretch by order (normal, fil, fill, filll) and shrink.
    pub stretch: [Scaled; 4],
    pub shrink: Scaled,
    /// Index into `items` of the best break so far (`best_page_break`).
    pub best_break: Option<usize>,
    pub least_cost: i64,
    pub best_size: Scaled,
    /// `\box255` is ready and the driver must start `\output` (tex.web §1025).
    pub output_request: bool,
    pub output_active: bool,
}

/// The list a box was made from, kept so `\unhbox`/`\unvbox` can unpack it (tex.web §1110).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum BoxContent {
    #[default]
    None,
    H(Vec<HItem>),
    V(Vec<VItem>),
}

/// What a box register holds (`BoxMaterial::list`): the packed box and, in TeX mode, its list.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct StoredBox {
    pub layout: LayoutBox,
    pub content: BoxContent,
}

/// Shipped-out typeset page with exact `Scaled` geometry, PDF links/bookmarks, and SyncTeX spans.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShippedPage {
    pub page_number: usize,
    pub display_number: i32,
    pub page_width: Scaled,
    pub page_height: Scaled,
    pub page_bg_rgba: Option<u32>,
    pub elements: Vec<LayoutElement>,
    pub outlines: Vec<OutlineEntry>,
    pub content_hash: u128,
}
