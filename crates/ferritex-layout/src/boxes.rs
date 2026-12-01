use ferritex_core::{FontKey, GlueSpec, LinkTarget, OutlineEntry, Scaled, SourceSpan, VectorOp};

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

/// Horizontal list item fed into the Knuth–Plass paragraph breaker.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum HItem {
    Glyph {
        ch: char,
        tfm_code: u8,
        font: FontKey,
        width: Scaled,
        height: Scaled,
        depth: Scaled,
        color_rgba: u32,
        span: SourceSpan,
    },
    Box(LayoutBox),
    Kern {
        width: Scaled,
    },
    Glue {
        spec: GlueSpec,
        span: SourceSpan,
    },
    Penalty {
        penalty: i32,
        width: Scaled,
        flagged: bool,
        hyphen_font: Option<(FontKey, u32, SourceSpan)>,
    },
    /// Mid-paragraph `\vspace` (`\vadjust` in TeX): injected immediately below the broken line.
    VAdjust {
        glue: GlueSpec,
        star: bool,
        span: SourceSpan,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BrokenLine {
    pub width: Scaled,
    pub height: Scaled,
    pub depth: Scaled,
    pub left_offset: Scaled,
    pub elements: Vec<LayoutElement>,
    pub vadjusts: Vec<(GlueSpec, bool, SourceSpan)>,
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
    pub spanning: bool,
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
    pub pending_spanning_floats: Vec<DeferredFloat>,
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
