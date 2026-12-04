//! Unified table-driven `ClassProfile` and package page geometry (`\documentclass`,
//! `\usepackage`, `\geometry`, `setspace`, and conference/journal style layouts).
//!
//! All dimensions and ratios in this module were measured directly against TeX Live's
//! `pdflatex` (`size10/11/12.clo`, `bk10/11/12.clo`, `geometry.sty`, `setspace.sty`,
//! and each class/package `.cls`/`.sty`).

use crate::vm::*;

/// Engine-private count register storing the active class kind (`bits 0..=7`) and
/// layout flags (`bits 8..=15`). Written exclusively by the VM; read by `ferritex-layout`.
pub(in crate::vm) const LAYOUT_CLASS_REG: usize = CountReg::LAYOUT_CLASS;
pub(in crate::vm) const LAYOUT_FLAG_EXPLICIT_DATE: i32 = 1 << 8;
pub(in crate::vm) const LAYOUT_FLAG_NONACM: i32 = 1 << 9;
pub(in crate::vm) const LAYOUT_FLAG_REVTEX_PREPRINT: i32 = 1 << 10;
pub(in crate::vm) const LAYOUT_FLAG_TIMES_FONT: i32 = 1 << 11;
pub(in crate::vm) const LAYOUT_FLAG_CUSTOM_GEOM: i32 = 1 << 12;
pub(in crate::vm) const LAYOUT_FLAG_TWOSIDE: i32 = 1 << 13;
pub(in crate::vm) const LAYOUT_FLAG_LATEX_DOC: i32 = 1 << 14;
pub(in crate::vm) const LAYOUT_FLAG_ZERO_ORIGIN: i32 = 1 << 15;
pub(in crate::vm) const LAYOUT_FLAG_IEEE_COMPSOC: i32 = 1 << 16;
pub(in crate::vm) const LAYOUT_FLAG_ACM_SIGCONF: i32 = 1 << 17;
pub(in crate::vm) const LAYOUT_FLAG_ACM_JOURNAL: i32 = 1 << 18;
pub(in crate::vm) const LAYOUT_FLAG_ACM_LARGE: i32 = 1 << 19;
pub(in crate::vm) const LAYOUT_FLAG_SIG_ALTERNATE: i32 = 1 << 20;
pub(in crate::vm) const LAYOUT_FLAG_AAMAS: i32 = 1 << 21;
/// Engine-private count register (`CountReg::SECTION_STYLE`) storing `sectsty` / `titlesec` section font flags
/// (`bits 0..=3`: sans-serif `cmssbx10` enabled for section levels `1..=4`, `bit 8`: IEEE conference/technote mode).
pub(in crate::vm) const SECTION_STYLE_REG: usize = CountReg::SECTION_STYLE;
pub(in crate::vm) const SECTION_STYLE_IEEE_CONF: i32 = 1 << 8;

const GEOM_STATE_MACRO: &str = "__ftx_geom_state";
pub(in crate::vm) const NORM_BLS_MACRO: &str = "ftxNormBls";
pub(in crate::vm) const NORM_FSIZE_MACRO: &str = "ftxNormFsize";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaperKind {
    Letter,
    A4,
    A5,
    B5,
    Legal,
    Executive,
    CsPaper,
    Acmsmall,
    Mnras,
}

impl PaperKind {
    pub fn dimensions_pt(self) -> (f64, f64) {
        match self {
            Self::Letter => (614.295, 794.96999),
            Self::A4 => (597.50787, 845.04684),
            Self::A5 => (421.10078, 597.50787),
            Self::B5 => (500.76479, 708.47737),
            Self::Legal => (614.295, 1011.78),
            Self::Executive => (524.0725, 758.835),
            Self::CsPaper => (569.12624, 776.9025),
            Self::Acmsmall => (487.8225, 722.7),
            Self::Mnras => (597.50787, 785.29605),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColMode {
    OneColDefault,
    TwoColDefault,
    FixedOneCol,
    FixedTwoCol,
}

#[derive(Clone, Copy, Debug)]
pub enum MarginH {
    /// `\oddsidemargin = \evensidemargin = (\paperwidth - \textwidth) / 2 - 1in`.
    Centered,
    /// Explicit `\oddsidemargin` and `\evensidemargin` in TeX `pt`.
    Fixed { osm: f64, esm: f64 },
}

#[derive(Clone, Copy, Debug)]
pub enum BlsSpec {
    Fixed(f64),
    ByPt { pt10: f64, pt11: f64, pt12: f64 },
}

impl BlsSpec {
    fn resolve(self, pt: u8) -> f64 {
        match self {
            Self::Fixed(v) => v,
            Self::ByPt { pt10, pt11, pt12 } => match pt {
                11 => pt11,
                12 => pt12,
                _ => pt10,
            },
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MeasuredGeometry {
    pub textwidth: f64,
    pub textheight: f64,
    pub columnsep: f64,
    pub margin_h: MarginH,
    pub topmargin: f64,
    pub headheight: f64,
    pub headsep: f64,
    pub footskip: f64,
    pub parindent: f64,
    pub baselineskip: BlsSpec,
    pub topskip: f64,
    pub parskip: f64,
}

#[derive(Clone, Copy, Debug)]
pub enum LayoutRule {
    /// Standard LaTeX `size10/11/12.clo` (`book_margins = false`) or `bk10/11/12.clo` (`true`).
    StandardClo { book_margins: bool },
    /// KOMA-Script `scrartcl`/`scrreprt` typearea DIV calculation.
    KomaScript,
    /// `IEEEtran.cls` (`journal`/`conference`, `compsoc`, `cspaper`, `draft`/`draftcls`/`draftclsnofoot`).
    IeeeTran,
    /// Fixed class dimensions measured from `pdflatex`.
    Measured(MeasuredGeometry),
}

#[derive(Clone, Copy, Debug)]
pub struct ClassProfile {
    pub names: &'static [&'static str],
    pub required_opt: Option<&'static str>,
    pub required_pt: Option<u8>,
    pub cls_kind: u8,
    pub standard: bool,
    pub default_pt: u8,
    pub default_paper: PaperKind,
    pub col_mode: ColMode,
    pub default_twoside: bool,
    pub flush_bottom: Option<bool>,
    pub times_font: bool,
    pub extra_flags: i32,
    pub layout: LayoutRule,
}

/// Ordered `ClassProfile` table: option/point-size specific rows precede fallback rows for the
/// same class name so the first matching entry wins.
pub static CLASS_PROFILES: &[ClassProfile] = &[
    // --- Standard LaTeX classes ---
    ClassProfile {
        names: &["article", "report"],
        required_opt: None,
        required_pt: None,
        cls_kind: 0,
        standard: true,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: None,
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::StandardClo { book_margins: false },
    },
    ClassProfile {
        names: &["book"],
        required_opt: None,
        required_pt: None,
        cls_kind: 0,
        standard: true,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: true,
        flush_bottom: None,
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::StandardClo { book_margins: true },
    },
    ClassProfile {
        names: &["scrartcl", "scrreprt"],
        required_opt: None,
        required_pt: None,
        cls_kind: 0,
        standard: true,
        default_pt: 11,
        default_paper: PaperKind::A4,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::KomaScript,
    },
    // --- AMS classes (`amsart`, `amsproc`) ---
    ClassProfile {
        names: &["amsproc"],
        required_opt: None,
        required_pt: None,
        cls_kind: 5,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: true,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 360.0,
            textheight: 584.0,
            columnsep: 10.0,
            margin_h: MarginH::Centered,
            topmargin: 22.215,
            headheight: 8.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 18.0,
            baselineskip: BlsSpec::ByPt { pt10: 12.0, pt11: 13.0, pt12: 14.0 },
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["amsart"],
        required_opt: None,
        required_pt: None,
        cls_kind: 5,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: true,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 360.0,
            textheight: 584.0,
            columnsep: 10.0,
            margin_h: MarginH::Centered,
            topmargin: 22.215,
            headheight: 8.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 12.0,
            baselineskip: BlsSpec::ByPt { pt10: 12.0, pt11: 13.0, pt12: 14.0 },
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    // --- Springer LNCS (`llncs`, `lncs`) ---
    ClassProfile {
        names: &["llncs", "lncs"],
        required_opt: None,
        required_pt: None,
        cls_kind: 6,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 347.12354,
            textheight: 549.13828,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 63.0, esm: 63.0 },
            topmargin: 16.0,
            headheight: 12.0,
            headsep: 16.0,
            footskip: 30.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    // --- IEEE (`IEEEtran`, `ieeeconf`, `ieeecolor`, `ieeetran4pscc`) ---
    ClassProfile {
        names: &["ieeetran", "ieeecolor", "ieeetran4pscc"],
        required_opt: None,
        required_pt: None,
        cls_kind: 1,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: None,
        times_font: true,
        extra_flags: LAYOUT_FLAG_TIMES_FONT,
        layout: LayoutRule::IeeeTran,
    },
    ClassProfile {
        names: &["ieeeconf"],
        required_opt: Some("a4paper"),
        required_pt: None,
        cls_kind: 1,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: true,
        extra_flags: LAYOUT_FLAG_TIMES_FONT,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 505.89,
            textheight: 684.0,
            columnsep: 14.45377,
            margin_h: MarginH::Fixed { osm: -34.85464, esm: -34.85464 },
            topmargin: 32.0,
            headheight: 0.0,
            headsep: 0.0,
            footskip: 28.90755,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 12.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["ieeeconf"],
        required_opt: None,
        required_pt: None,
        cls_kind: 1,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: true,
        extra_flags: LAYOUT_FLAG_TIMES_FONT,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 505.89,
            textheight: 684.0,
            columnsep: 14.45377,
            margin_h: MarginH::Fixed { osm: -18.06749, esm: -18.06749 },
            topmargin: -22.0,
            headheight: 0.0,
            headsep: 0.0,
            footskip: 28.90755,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 12.0,
            parskip: 0.0,
        }),
    },
    // --- APS REVTeX (`revtex4-2`, `revtex4-1`, `revtex4`) ---
    ClassProfile {
        names: &["revtex4-2", "revtex4-1", "revtex4"],
        required_opt: Some("reprint"),
        required_pt: None,
        cls_kind: 2,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedTwoCol,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 510.0,
            textheight: 672.0,
            columnsep: 18.0,
            margin_h: MarginH::Fixed { osm: -18.06749, esm: -18.06749 },
            topmargin: -61.0,
            headheight: 25.0,
            headsep: 16.0,
            footskip: 30.0,
            parindent: 10.0,
            baselineskip: BlsSpec::ByPt { pt10: 11.5, pt11: 12.0, pt12: 12.0 },
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["revtex4-2", "revtex4-1", "revtex4"],
        required_opt: Some("twocolumn"),
        required_pt: None,
        cls_kind: 2,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedTwoCol,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 510.0,
            textheight: 672.0,
            columnsep: 18.0,
            margin_h: MarginH::Fixed { osm: -18.06749, esm: -18.06749 },
            topmargin: -61.0,
            headheight: 25.0,
            headsep: 16.0,
            footskip: 30.0,
            parindent: 10.0,
            baselineskip: BlsSpec::ByPt { pt10: 11.5, pt11: 12.0, pt12: 12.0 },
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["revtex4-2", "revtex4-1", "revtex4"],
        required_opt: Some("preprint"),
        required_pt: None,
        cls_kind: 2,
        standard: false,
        default_pt: 12,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedOneCol,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: LAYOUT_FLAG_REVTEX_PREPRINT,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 468.0,
            textheight: 665.5,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: -37.0,
            headheight: 12.0,
            headsep: 25.0,
            footskip: 30.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(21.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["revtex4-2", "revtex4-1", "revtex4"],
        required_opt: None,
        required_pt: None,
        cls_kind: 2,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 510.0,
            textheight: 672.0,
            columnsep: 18.0,
            margin_h: MarginH::Fixed { osm: -18.06749, esm: -18.06749 },
            topmargin: -61.0,
            headheight: 25.0,
            headsep: 16.0,
            footskip: 30.0,
            parindent: 10.0,
            baselineskip: BlsSpec::ByPt { pt10: 11.5, pt11: 12.0, pt12: 12.0 },
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    // --- ACM (`acmart`, `aamas`, `sigconf`, `sigplanconf`, `acmsmall`, `acmlarge`, `sig-alternate`) ---
    ClassProfile {
        names: &["acmart"],
        required_opt: Some("sigplan"),
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 505.89,
            textheight: 646.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -18.06749, esm: -18.06749 },
            topmargin: -27.0,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["sigplanconf"],
        required_opt: None,
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 505.89,
            textheight: 646.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -18.06749, esm: -18.06749 },
            topmargin: -27.0,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["aamas"],
        required_opt: None,
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_SIGCONF | LAYOUT_FLAG_AAMAS | LAYOUT_FLAG_NONACM,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 506.295,
            textheight: 626.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -18.26999, esm: -18.26999 },
            topmargin: -15.26999,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(11.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["acmart"],
        required_opt: Some("sigconf"),
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_SIGCONF | LAYOUT_FLAG_NONACM,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 506.295,
            textheight: 626.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -18.26999, esm: -18.26999 },
            topmargin: -15.26999,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(11.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["acmart"],
        required_opt: Some("sigchi"),
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_SIGCONF | LAYOUT_FLAG_NONACM,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 506.295,
            textheight: 626.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -18.26999, esm: -18.26999 },
            topmargin: -15.26999,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(11.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["acmart", "acmtog"],
        required_opt: Some("acmtog"),
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_SIGCONF,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 506.295,
            textheight: 626.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -18.26999, esm: -18.26999 },
            topmargin: -15.26999,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(11.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["sigconf", "sigchi", "acmtog"],
        required_opt: None,
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_SIGCONF | LAYOUT_FLAG_NONACM,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 506.295,
            textheight: 626.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -18.26999, esm: -18.26999 },
            topmargin: -15.26999,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(11.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["sig-alternate", "sig-alternate-05-2015", "acm_proc_article-sp"],
        required_opt: None,
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_SIG_ALTERNATE | LAYOUT_FLAG_NONACM,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 504.0,
            textheight: 666.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -18.26999, esm: -18.26999 },
            topmargin: -55.26999,
            headheight: 12.0,
            headsep: 25.0,
            footskip: 30.0,
            parindent: 9.0,
            baselineskip: BlsSpec::ByPt { pt10: 10.5, pt11: 12.0, pt12: 12.0 },
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["acmart"],
        required_opt: Some("acmsmall"),
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Acmsmall,
        col_mode: ColMode::OneColDefault,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_JOURNAL,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 395.8225,
            textheight: 574.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: -26.26999, esm: -26.26999 },
            topmargin: -14.26999,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 24.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["acmsmall"],
        required_opt: None,
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Acmsmall,
        col_mode: ColMode::OneColDefault,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_JOURNAL,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 395.8225,
            textheight: 574.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: -26.26999, esm: -26.26999 },
            topmargin: -14.26999,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 24.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["acmart"],
        required_opt: Some("acmlarge"),
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_JOURNAL | LAYOUT_FLAG_ACM_LARGE,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 452.295,
            textheight: 550.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 8.73001, esm: 8.73001 },
            topmargin: 5.73001,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 24.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["acmlarge"],
        required_opt: None,
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_JOURNAL | LAYOUT_FLAG_ACM_LARGE,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 452.295,
            textheight: 550.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 8.73001, esm: 8.73001 },
            topmargin: 5.73001,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 24.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["acmart"],
        required_opt: None,
        required_pt: None,
        cls_kind: 3,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: LAYOUT_FLAG_ACM_JOURNAL,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 430.00462,
            textheight: 560.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 1.44614, esm: 38.30426 },
            topmargin: -3.87262,
            headheight: 13.0,
            headsep: 14.0,
            footskip: 12.0,
            parindent: 10.0,
            baselineskip: BlsSpec::Fixed(13.75),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    // --- Elsevier (`elsarticle`, `elsart`, `elsart3p`, `elsart5p`) ---
    ClassProfile {
        names: &["elsarticle", "elsart"],
        required_opt: Some("5p"),
        required_pt: None,
        cls_kind: 8,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 522.0,
            textheight: 682.0,
            columnsep: 18.0,
            margin_h: MarginH::Fixed { osm: -34.51605, esm: -34.51605 },
            topmargin: -52.74657,
            headheight: 50.0,
            headsep: 12.0,
            footskip: 18.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["elsart5p"],
        required_opt: None,
        required_pt: None,
        cls_kind: 8,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 522.0,
            textheight: 682.0,
            columnsep: 18.0,
            margin_h: MarginH::Fixed { osm: -34.51605, esm: -34.51605 },
            topmargin: -52.74657,
            headheight: 50.0,
            headsep: 12.0,
            footskip: 18.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["elsarticle", "elsart"],
        required_opt: Some("3p"),
        required_pt: None,
        cls_kind: 7,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: None,
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 468.0,
            textheight: 622.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -7.51605, esm: -7.51605 },
            topmargin: -22.74657,
            headheight: 50.0,
            headsep: 12.0,
            footskip: 18.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["elsart3p"],
        required_opt: None,
        required_pt: None,
        cls_kind: 7,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: None,
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 468.0,
            textheight: 622.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -7.51605, esm: -7.51605 },
            topmargin: -22.74657,
            headheight: 50.0,
            headsep: 12.0,
            footskip: 18.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["elsarticle", "elsart"],
        required_opt: Some("1p"),
        required_pt: None,
        cls_kind: 9,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::FixedOneCol,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 384.0,
            textheight: 562.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 34.48395, esm: 34.48395 },
            topmargin: 7.25343,
            headheight: 50.0,
            headsep: 12.0,
            footskip: 12.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["elsarticle", "elsart"],
        required_opt: None,
        required_pt: None,
        cls_kind: 0,
        standard: true,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: None,
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::StandardClo { book_margins: false },
    },
    // --- Springer SVJour3 (`svjour3`, `svjour`, `svjour2`) ---
    ClassProfile {
        names: &["svjour3", "svjour", "svjour2"],
        required_opt: Some("twocolumn"),
        required_pt: None,
        cls_kind: 11,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::FixedTwoCol,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 495.0,
            textheight: 665.79448,
            columnsep: 17.07164,
            margin_h: MarginH::Fixed { osm: -30.0, esm: -30.0 },
            topmargin: -10.0,
            headheight: 12.0,
            headsep: 15.51512,
            footskip: 30.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(12.5),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["svjour3", "svjour", "svjour2"],
        required_opt: Some("smallextended"),
        required_pt: None,
        cls_kind: 6,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 338.0,
            textheight: 551.98328,
            columnsep: 19.26015,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: -10.0,
            headheight: 12.0,
            headsep: 15.51512,
            footskip: 30.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["svjour3", "svjour", "svjour2"],
        required_opt: None,
        required_pt: None,
        cls_kind: 6,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 347.0,
            textheight: 563.36464,
            columnsep: 19.26015,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: -10.0,
            headheight: 12.0,
            headsep: 15.51512,
            footskip: 30.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(11.5),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    // --- Astronomy & Astrophysics (`aa`) ---
    ClassProfile {
        names: &["aa"],
        required_opt: Some("referee"),
        required_pt: None,
        cls_kind: 4,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::FixedOneCol,
        default_twoside: true,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 392.64803,
            textheight: 705.0,
            columnsep: 11.38109,
            margin_h: MarginH::Fixed { osm: -29.59087, esm: -29.59087 },
            topmargin: -40.25125,
            headheight: 12.0,
            headsep: 12.0,
            footskip: 20.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(18.33708),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["aa"],
        required_opt: None,
        required_pt: None,
        cls_kind: 4,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::A4,
        col_mode: ColMode::TwoColDefault,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 523.5307,
            textheight: 705.0,
            columnsep: 11.38109,
            margin_h: MarginH::Fixed { osm: -35.2814, esm: -35.2814 },
            topmargin: -40.25125,
            headheight: 12.0,
            headsep: 12.0,
            footskip: 20.0,
            parindent: 15.0,
            baselineskip: BlsSpec::Fixed(11.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    // --- MNRAS (`mnras`, `mn2e`) ---
    ClassProfile {
        names: &["mn2e"],
        required_opt: Some("onecolumn"),
        required_pt: None,
        cls_kind: 10,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::A4,
        col_mode: ColMode::FixedOneCol,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 504.0,
            textheight: 682.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -24.0, esm: -24.0 },
            topmargin: 0.0,
            headheight: 14.0,
            headsep: 15.0,
            footskip: 22.0,
            parindent: 18.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 9.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["mn2e"],
        required_opt: None,
        required_pt: None,
        cls_kind: 10,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::A4,
        col_mode: ColMode::TwoColDefault,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 504.0,
            textheight: 682.0,
            columnsep: 24.0,
            margin_h: MarginH::Fixed { osm: -30.0, esm: -30.0 },
            topmargin: 0.0,
            headheight: 14.0,
            headsep: 15.0,
            footskip: 22.0,
            parindent: 18.0,
            baselineskip: BlsSpec::Fixed(11.0),
            topskip: 9.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["mnras"],
        required_opt: Some("onecolumn"),
        required_pt: None,
        cls_kind: 10,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Mnras,
        col_mode: ColMode::FixedOneCol,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 508.0,
            textheight: 682.0,
            columnsep: 20.0,
            margin_h: MarginH::Fixed { osm: -24.0, esm: -24.0 },
            topmargin: -48.0,
            headheight: 14.0,
            headsep: 15.0,
            footskip: 22.0,
            parindent: 9.0,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 9.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["mnras"],
        required_opt: None,
        required_pt: None,
        cls_kind: 10,
        standard: false,
        default_pt: 9,
        default_paper: PaperKind::Mnras,
        col_mode: ColMode::TwoColDefault,
        default_twoside: true,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 508.0,
            textheight: 682.0,
            columnsep: 20.0,
            margin_h: MarginH::Fixed { osm: -30.0, esm: -30.0 },
            topmargin: -48.0,
            headheight: 14.0,
            headsep: 15.0,
            footskip: 22.0,
            parindent: 9.0,
            baselineskip: BlsSpec::Fixed(11.0),
            topskip: 9.0,
            parskip: 0.0,
        }),
    },
    // --- IOP (`iopart`: note `[11pt]` maps to `iopart12.clo` in `iopart.cls`!) ---
    ClassProfile {
        names: &["iopart"],
        required_opt: None,
        required_pt: Some(12),
        cls_kind: 12,
        standard: false,
        default_pt: 12,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedOneCol,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 446.39996,
            textheight: 672.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: -12.0,
            headheight: 14.0,
            headsep: 14.0,
            footskip: 24.0,
            parindent: 23.49976,
            baselineskip: BlsSpec::Fixed(16.0),
            topskip: 12.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["iopart"],
        required_opt: None,
        required_pt: Some(11),
        cls_kind: 12,
        standard: false,
        default_pt: 12,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedOneCol,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 446.39996,
            textheight: 672.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: -12.0,
            headheight: 14.0,
            headsep: 14.0,
            footskip: 24.0,
            parindent: 23.49976,
            baselineskip: BlsSpec::Fixed(16.0),
            topskip: 12.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["iopart"],
        required_opt: None,
        required_pt: None,
        cls_kind: 12,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedOneCol,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 372.0,
            textheight: 588.0,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: 24.0, esm: 24.0 },
            topmargin: 0.0,
            headheight: 12.0,
            headsep: 12.0,
            footskip: 20.0,
            parindent: 20.00003,
            baselineskip: BlsSpec::Fixed(12.0),
            topskip: 10.0,
            parskip: 0.0,
        }),
    },
    // --- AAS / ApJ (`aastex63`, `aastex631`, `aastex62`, `aastex`, `emulateapj`) ---
    ClassProfile {
        names: &["emulateapj"],
        required_opt: None,
        required_pt: None,
        cls_kind: 13,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::TwoColDefault,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 513.11743,
            textheight: 657.3189,
            columnsep: 28.58437,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: 0.0,
            headheight: 10.84006,
            headsep: 36.135,
            footskip: 30.0,
            parindent: 9.03374,
            baselineskip: BlsSpec::Fixed(12.5),
            topskip: 12.5,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["aastex63", "aastex631", "aastex62", "aastex"],
        required_opt: Some("twocolumn"),
        required_pt: None,
        cls_kind: 13,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedTwoCol,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 513.11743,
            textheight: 657.3189,
            columnsep: 28.58437,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: 0.0,
            headheight: 10.84006,
            headsep: 36.135,
            footskip: 30.0,
            parindent: 9.03374,
            baselineskip: BlsSpec::Fixed(12.5),
            topskip: 12.5,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["aastex63", "aastex631", "aastex62", "aastex"],
        required_opt: Some("preprint"),
        required_pt: None,
        cls_kind: 13,
        standard: false,
        default_pt: 12,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedOneCol,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 513.11743,
            textheight: 657.3189,
            columnsep: 28.58437,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: 0.0,
            headheight: 10.84006,
            headsep: 36.135,
            footskip: 30.0,
            parindent: 9.03374,
            baselineskip: BlsSpec::Fixed(15.0),
            topskip: 15.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["aastex63", "aastex631", "aastex62", "aastex"],
        required_opt: None,
        required_pt: None,
        cls_kind: 13,
        standard: false,
        default_pt: 10,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 513.11743,
            textheight: 657.3189,
            columnsep: 28.58437,
            margin_h: MarginH::Fixed { osm: 0.0, esm: 0.0 },
            topmargin: 0.0,
            headheight: 10.84006,
            headsep: 36.135,
            footskip: 30.0,
            parindent: 9.03374,
            baselineskip: BlsSpec::Fixed(12.5),
            topskip: 12.5,
            parskip: 0.0,
        }),
    },
    // --- ACS (`achemso`) ---
    ClassProfile {
        names: &["achemso"],
        required_opt: Some("layout=twocolumn"),
        required_pt: None,
        cls_kind: 26,
        standard: false,
        default_pt: 12,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedTwoCol,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 504.46736,
            textheight: 711.03438,
            columnsep: 23.04674,
            margin_h: MarginH::Fixed { osm: -17.35617, esm: -17.35617 },
            topmargin: -73.13501,
            headheight: 12.0,
            headsep: 25.0,
            footskip: 30.0,
            parindent: 9.3894,
            baselineskip: BlsSpec::Fixed(14.5),
            topskip: 12.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["achemso"],
        required_opt: Some("layout=two-column"),
        required_pt: None,
        cls_kind: 26,
        standard: false,
        default_pt: 12,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedTwoCol,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 504.46736,
            textheight: 711.03438,
            columnsep: 23.04674,
            margin_h: MarginH::Fixed { osm: -17.35617, esm: -17.35617 },
            topmargin: -73.13501,
            headheight: 12.0,
            headsep: 25.0,
            footskip: 30.0,
            parindent: 9.3894,
            baselineskip: BlsSpec::Fixed(14.5),
            topskip: 12.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["achemso"],
        required_opt: Some("twocolumn"),
        required_pt: None,
        cls_kind: 26,
        standard: false,
        default_pt: 12,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::FixedTwoCol,
        default_twoside: false,
        flush_bottom: Some(true),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 504.46736,
            textheight: 711.03438,
            columnsep: 23.04674,
            margin_h: MarginH::Fixed { osm: -17.35617, esm: -17.35617 },
            topmargin: -73.13501,
            headheight: 12.0,
            headsep: 25.0,
            footskip: 30.0,
            parindent: 9.3894,
            baselineskip: BlsSpec::Fixed(14.5),
            topskip: 12.0,
            parskip: 0.0,
        }),
    },
    ClassProfile {
        names: &["achemso"],
        required_opt: None,
        required_pt: None,
        cls_kind: 26,
        standard: false,
        default_pt: 12,
        default_paper: PaperKind::Letter,
        col_mode: ColMode::OneColDefault,
        default_twoside: false,
        flush_bottom: Some(false),
        times_font: false,
        extra_flags: 0,
        layout: LayoutRule::Measured(MeasuredGeometry {
            textwidth: 469.75539,
            textheight: 650.43037,
            columnsep: 10.0,
            margin_h: MarginH::Fixed { osm: -0.00018, esm: -0.00018 },
            topmargin: -37.00018,
            headheight: 12.0,
            headsep: 25.0,
            footskip: 30.0,
            parindent: 17.62482,
            baselineskip: BlsSpec::Fixed(14.5),
            topskip: 12.0,
            parskip: 0.0,
        }),
    },
];

pub fn lookup_class_profile(cls_lower: &str, opts: &[&str], explicit_pt: Option<u8>) -> &'static ClassProfile {
    let has_opt = |needle: &str| {
        opts.iter().any(|o| {
            o.eq_ignore_ascii_case(needle)
                || (needle.contains('=')
                    && o.chars()
                        .filter(|c| !c.is_whitespace())
                        .collect::<String>()
                        .eq_ignore_ascii_case(needle))
        })
    };
    for prof in CLASS_PROFILES {
        let name_match = prof.names.contains(&cls_lower)
            || (prof.cls_kind == 13
                && cls_lower.starts_with("aastex")
                && prof.names.contains(&"aastex63"));
        if !name_match {
            continue;
        }
        if let Some(req_opt) = prof.required_opt {
            if !has_opt(req_opt) {
                continue;
            }
        }
        if let Some(req_pt) = prof.required_pt {
            if explicit_pt != Some(req_pt) {
                continue;
            }
        }
        return prof;
    }
    // Unknown classes fall back to `article` (`CLASS_PROFILES[0]`).
    &CLASS_PROFILES[0]
}

/// Classes recognized without emitting the "Document class '...' is not supported; using article"
/// warning. Note: `book` is intentionally omitted here because `diagnostics.rs` tests that
/// `\documentclass{book}` emits its unsupported-class warning while still receiving book geometry.
pub fn is_supported_class_name(cls_lower: &str) -> bool {
    matches!(
        cls_lower,
        "article"
            | "ieeetran"
            | "ieeeconf"
            | "acmart"
            | "aamas"
            | "acm_proc_article-sp"
            | "revtex4-2"
            | "revtex4-1"
            | "revtex4"
            | "sigconf"
            | "amsart"
            | "amsproc"
            | "llncs"
            | "elsarticle"
            | "svjour3"
            | "aa"
            | "mnras"
            | "mn2e"
            | "achemso"
            | "scrartcl"
            | "iopart"
            | "eptcs"
            | "aastex63"
            | "aastex631"
            | "aastex62"
            | "aastex"
            | "emulateapj"
            | "imsart"
            | "jmlr"
            | "siamltex"
            | "siamart"
            | "siamart190516"
            | "ieeecolor"
            | "ifacconf"
            | "jhep"
            | "svjour"
            | "svjour2"
            | "svmult"
            | "new_tlp"
            | "jfpda"
            | "ieeetran4pscc"
            | "sig-alternate"
            | "sig-alternate-05-2015"
            | "sigplanconf"
            | "elsart"
            | "elsart3p"
            | "elsart5p"
            | "ws-ijmpa"
            | "ws-p8-50x6-00"
            | "pos"
            | "jinst"
            | "appolb"
            | "actapoly"
            | "mdpi"
            | "iopconfser"
            | "jpconf"
            | "spie"
            | "lncs"
            | "entcs"
            | "lipics-v2019"
            | "lipics-v2021"
            | "lipics"
            | "acmsmall"
            | "acmlarge"
            | "acmtog"
            | "sigchi"
            | "vgtc"
            | "standalone"
            | "subfiles"
            | "lmcs"
            | "ectjedit"
            | "eptcs-modified"
            | "zeus_paper"
            | "frontiersscns"
            | "ws-procs9x6"
            | "copernicus"
    ) || cls_lower.starts_with("aastex")
}

pub(in crate::vm) fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, b) in s.bytes().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

/// Persistent `geometry.sty` state across `\usepackage[...]{geometry}` and `\geometry{...}`,
/// serialized into `\__ftx_geom_state` so `Eqtb` + `MacroArena` checkpoints capture it cleanly.
#[derive(Clone, Debug, Default)]
struct GeometryState {
    lmargin: Option<Scaled>,
    rmargin: Option<Scaled>,
    tmargin: Option<Scaled>,
    bmargin: Option<Scaled>,
    width: Option<Scaled>,
    textwidth: Option<Scaled>,
    height: Option<Scaled>,
    textheight: Option<Scaled>,
    lines: Option<i32>,
    hscale: Option<String>,
    vscale: Option<String>,
    hbody: bool,
    vbody: bool,
    includehead: bool,
    includefoot: bool,
    heightrounded: bool,
    twoside: Option<bool>,
    landscape: Option<bool>,
    bindingoffset: Scaled,
    hmarginratio: Option<(i64, i64)>,
    vmarginratio: Option<(i64, i64)>,
    pass: bool,
}

impl GeometryState {
    fn encode(&self) -> String {
        let opt_sp = |o: Option<Scaled>| o.map_or(String::from("_"), |s| s.sp().to_string());
        let opt_i32 = |o: Option<i32>| o.map_or(String::from("_"), |v| v.to_string());
        let opt_str = |o: &Option<String>| o.as_deref().unwrap_or("_").to_string();
        let opt_bool = |o: Option<bool>| match o {
            Some(true) => "1",
            Some(false) => "0",
            None => "_",
        };
        let opt_rat = |o: Option<(i64, i64)>| {
            o.map_or(String::from("_"), |(a, b)| format!("{a}:{b}"))
        };
        format!(
            "{};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{};{}",
            opt_sp(self.lmargin),
            opt_sp(self.rmargin),
            opt_sp(self.tmargin),
            opt_sp(self.bmargin),
            opt_sp(self.width),
            opt_sp(self.textwidth),
            opt_sp(self.height),
            opt_sp(self.textheight),
            opt_i32(self.lines),
            opt_str(&self.hscale),
            opt_str(&self.vscale),
            i32::from(self.hbody),
            i32::from(self.vbody),
            i32::from(self.includehead),
            i32::from(self.includefoot),
            i32::from(self.heightrounded),
            opt_bool(self.twoside),
            opt_bool(self.landscape),
            self.bindingoffset.sp(),
            opt_rat(self.hmarginratio),
            opt_rat(self.vmarginratio),
            i32::from(self.pass),
        )
    }

    fn decode(s: &str) -> Self {
        let parts: Vec<&str> = s.trim().split(';').collect();
        if parts.len() < 22 {
            return Self::default();
        }
        let sp = |p: &str| {
            if p == "_" {
                None
            } else {
                p.parse::<i32>().ok().map(Scaled::from_sp)
            }
        };
        let ob = |p: &str| match p {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        let rat = |p: &str| {
            let (a, b) = p.split_once(':')?;
            Some((a.parse::<i64>().ok()?, b.parse::<i64>().ok()?))
        };
        Self {
            lmargin: sp(parts[0]),
            rmargin: sp(parts[1]),
            tmargin: sp(parts[2]),
            bmargin: sp(parts[3]),
            width: sp(parts[4]),
            textwidth: sp(parts[5]),
            height: sp(parts[6]),
            textheight: sp(parts[7]),
            lines: if parts[8] == "_" { None } else { parts[8].parse().ok() },
            hscale: if parts[9] == "_" { None } else { Some(parts[9].to_string()) },
            vscale: if parts[10] == "_" { None } else { Some(parts[10].to_string()) },
            hbody: parts[11] == "1",
            vbody: parts[12] == "1",
            includehead: parts[13] == "1",
            includefoot: parts[14] == "1",
            heightrounded: parts[15] == "1",
            twoside: ob(parts[16]),
            landscape: ob(parts[17]),
            bindingoffset: parts[18].parse::<i32>().map_or(Scaled::ZERO, Scaled::from_sp),
            hmarginratio: rat(parts[19]),
            vmarginratio: rat(parts[20]),
            pass: parts[21] == "1",
        }
    }
}

#[allow(clippy::too_many_arguments)]
struct ResolvedPageBox {
    tw: Scaled,
    th: Scaled,
    cs: Scaled,
    osm: Scaled,
    esm: Scaled,
    tm: Scaled,
    hh: Scaled,
    hs: Scaled,
    fs: Scaled,
    pi: Scaled,
    bls: Scaled,
    ts: Scaled,
    ps: Scaled,
    twocol: bool,
    flush_bottom: bool,
    zero_origin: bool,
}

impl<'a> TexVm<'a> {
    fn set_if_bool(&mut self, name: &str, cond: bool) {
        let id = self.interner.intern(name);
        let prim = if cond { PrimId::IfTrue } else { PrimId::IfFalse };
        self.eqtb.set_cs(id, CsBinding::Primitive(prim as u16), true);
    }

    pub(in crate::vm) fn record_class_normal_metrics(
        &mut self,
        norm_fsize: Scaled,
        norm_bls: Scaled,
        span: SourceSpan,
    ) {
        self.set_other_str_macro(
            NORM_FSIZE_MACRO,
            &format!("{}sp", norm_fsize.sp()),
            true,
            span,
        );
        self.set_other_str_macro(NORM_BLS_MACRO, &format!("{}sp", norm_bls.sp()), true, span);
        self.install_setspace_macros(norm_bls, span);
    }

    fn install_setspace_macros(&mut self, norm_bls: Scaled, span: SourceSpan) {
        let bls_str = format!("{}sp", norm_bls.sp());
        self.set_other_str_macro(NORM_BLS_MACRO, &bls_str, true, span);
        self.define_simple_macro(
            "setstretch",
            1,
            "\\def\\baselinestretch{#1}\\baselineskip=#1\\dimexpr\\ftxNormBls\\relax\\normalbaselineskip=\\baselineskip",
            span,
        );
        self.define_simple_macro("singlespacing", 0, "\\setstretch{1}", span);
        let pt = self.base_font_pt.round() as i32;
        let (onehalf, double) = match pt {
            11 => ("1.213", "1.618"),
            12 => ("1.241", "1.655"),
            _ => ("1.25", "1.667"),
        };
        self.define_simple_macro("onehalfspacing", 0, &format!("\\setstretch{{{onehalf}}}"), span);
        self.define_simple_macro("doublespacing", 0, &format!("\\setstretch{{{double}}}"), span);
    }

    #[allow(clippy::too_many_arguments)]
    fn write_resolved_page_box(&mut self, b: &ResolvedPageBox) {
        let origin = if b.zero_origin {
            Scaled::ZERO
        } else {
            Scaled::from_pt_f64(72.27)
        };
        let hoff = (origin + b.osm).max(Scaled::from_pt_int(8));
        let voff = (origin + b.tm + b.hh + b.hs).max(Scaled::from_pt_int(8));
        let col_w = if b.twocol {
            Scaled::from_sp(((b.tw - b.cs).sp()).max(1) / 2)
        } else {
            b.tw
        };

        self.eqtb
            .set_count(CountReg::COLUMN_COUNT, if b.twocol { 2 } else { 1 }, true);
        self.eqtb
            .set_count(CountReg::FLUSH_BOTTOM, i32::from(b.flush_bottom), true);
        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, b.tw, true);
        self.eqtb.set_dimen(DimenReg::COLUMN_SEP, b.cs, true);
        self.eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
        self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, true);
        self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, col_w, true);
        self.eqtb
            .set_skip(SkipReg::LATEX_HEADWIDTH, GlueSpec::fixed(b.tw), true);
        self.eqtb.set_dimen(DimenReg::LATEX_FBWIDTH, b.tw, true);
        self.eqtb.set_dimen(DimenReg::VSIZE, b.th, true);
        self.eqtb.set_dimen(DimenReg::LATEX_ODDSIDEMARGIN, b.osm, true);
        self.eqtb.set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, b.esm, true);
        self.eqtb.set_dimen(DimenReg::LATEX_TOPMARGIN, b.tm, true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADHEIGHT, b.hh, true);
        self.eqtb.set_dimen(DimenReg::LATEX_HEADSEP, b.hs, true);
        self.eqtb.set_dimen(DimenReg::LATEX_FOOTSKIP, b.fs, true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, hoff, true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, voff, true);
        self.eqtb.set_dimen(DimenReg::PARINDENT, b.pi, true);
        self.eqtb
            .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(b.bls), true);
        self.eqtb
            .set_skip(SkipReg::LATEX_NORMALBASELINESKIP, GlueSpec::fixed(b.bls), true);
        let mut ts = self.eqtb.skip(SkipReg::TOPSKIP);
        ts.width = b.ts;
        self.eqtb.set_skip(SkipReg::TOPSKIP, ts, true);
        let parskip_spec = if b.ps.sp() > 0 {
            GlueSpec::fixed(b.ps)
        } else if (self.eqtb.count(LAYOUT_CLASS_REG) & 0xFF) == 1 {
            let fpt = (self.eqtb.font().size_sp.to_pt_f64()).max(8.0);
            GlueSpec::new(
                Scaled::ZERO,
                Scaled::from_pt_f64(0.09 * fpt),
                Scaled::from_pt_f64(0.045 * fpt),
            )
        } else {
            // `latex.ltx`: `\parskip 0\p@ \@plus \p@`
            GlueSpec::new(Scaled::ZERO, Scaled::ONE_PT, Scaled::ZERO)
        };
        self.eqtb.set_skip(SkipReg::PARSKIP, parskip_spec, true);
        self.set_if_bool("if@twocolumn", b.twocol);
    }

    /// Execute `\documentclass[opts]{cls}` via the unified `ClassProfile` table.
    pub(in crate::vm) fn execute_document_class(
        &mut self,
        opt_str: &str,
        class_raw: &str,
        span: SourceSpan,
    ) -> Option<StomachCommand> {
        let cls_clean = class_raw.trim();
        let cls_base = cls_clean.rsplit('/').next().unwrap_or(cls_clean);
        let cls_lower = cls_base.to_ascii_lowercase();

        let loaded_local_cls = !is_supported_class_name(&cls_lower)
            && cls_lower != "book"
            && self.try_load_local_class(cls_clean, span);
        if !is_supported_class_name(&cls_lower) && !loaded_local_cls {
            self.report(
                Severity::Warning,
                span,
                format!(
                    "Document class `{cls_clean}' is not supported by the built-in LaTeX layer; using article"
                ),
            );
        }

        let opts: Vec<&str> = split_top_level_commas(opt_str)
            .into_iter()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let has_opt = |needle: &str| opts.iter().any(|o| o.eq_ignore_ascii_case(needle));

        let explicit_pt: Option<u8> = if has_opt("12pt") {
            Some(12)
        } else if has_opt("11pt") {
            Some(11)
        } else if has_opt("10pt") {
            Some(10)
        } else if has_opt("9pt") {
            Some(9)
        } else {
            None
        };

        let prof = lookup_class_profile(&cls_lower, &opts, explicit_pt);
        let eff_pt = if cls_lower == "iopart" && explicit_pt == Some(11) {
            12
        } else {
            explicit_pt.unwrap_or(prof.default_pt)
        };
        self.base_font_pt = f64::from(eff_pt);
        self.eqtb.set_count(CountReg::LATEX_SECNUMDEPTH, 3, true);
        let ptsize_digit = match eff_pt {
            12 => "2",
            11 => "1",
            _ => "0",
        };
        self.define_simple_macro("@ptsize", 0, ptsize_digit, span);
        self.eqtb
            .set_count(CountReg::CLASS_PT, i32::from(eff_pt), true);

        let paper = if has_opt("letterpaper") {
            PaperKind::Letter
        } else if has_opt("a4paper") {
            PaperKind::A4
        } else if has_opt("cspaper") {
            PaperKind::CsPaper
        } else if has_opt("a5paper") {
            PaperKind::A5
        } else if has_opt("b5paper") {
            PaperKind::B5
        } else if has_opt("legalpaper") {
            PaperKind::Legal
        } else if has_opt("executivepaper") {
            PaperKind::Executive
        } else {
            prof.default_paper
        };
        let (mut pw_pt, mut ph_pt) = paper.dimensions_pt();
        if has_opt("landscape") && pw_pt < ph_pt {
            core::mem::swap(&mut pw_pt, &mut ph_pt);
        }
        self.eqtb
            .set_dimen(DimenReg::PDF_PAGE_WIDTH, Scaled::from_pt_f64(pw_pt), true);
        self.eqtb
            .set_dimen(DimenReg::PDF_PAGE_HEIGHT, Scaled::from_pt_f64(ph_pt), true);

        let twocol = match prof.col_mode {
            ColMode::FixedOneCol => false,
            ColMode::FixedTwoCol => true,
            ColMode::TwoColDefault => !has_opt("onecolumn"),
            ColMode::OneColDefault => has_opt("twocolumn") && !has_opt("onecolumn"),
        };
        let twoside = if has_opt("oneside") {
            false
        } else if has_opt("twoside") {
            true
        } else {
            prof.default_twoside
        };

        // Reset any stale geometry/spacing macro state and install LaTeX math + normal font size.
        for reset_name in [GEOM_STATE_MACRO, NORM_BLS_MACRO, NORM_FSIZE_MACRO] {
            let cid = self.interner.intern(reset_name);
            self.eqtb.set_cs(cid, CsBinding::Undefined, true);
        }
        self.set_other_str_macro("baselinestretch", "1", true, span);
        self.init_latex_math_parameters();
        self.set_latex_size(LatexSize::Normal);

        self.eqtb.set_count(SECTION_STYLE_REG, 0, true);
        let mut flags = (self.eqtb.count(LAYOUT_CLASS_REG) & LAYOUT_FLAG_EXPLICIT_DATE)
            | i32::from(prof.cls_kind)
            | LAYOUT_FLAG_LATEX_DOC
            | prof.extra_flags;
        if has_opt("nonacm") {
            flags |= LAYOUT_FLAG_NONACM;
        }
        if has_opt("compsoc") {
            flags |= LAYOUT_FLAG_IEEE_COMPSOC;
            flags &= !LAYOUT_FLAG_TIMES_FONT;
        }
        if twoside {
            flags |= LAYOUT_FLAG_TWOSIDE;
        }
        let want_times = (prof.times_font && !has_opt("compsoc")) || has_opt("times");
        if want_times {
            flags |= LAYOUT_FLAG_TIMES_FONT;
            self.fonts.activate_times_virtual_fonts(self.vfs);
        } else if prof.cls_kind == 3 && (flags & LAYOUT_FLAG_SIG_ALTERNATE) == 0 {
            self.fonts.activate_libertine_virtual_fonts(self.vfs);
            for sans_tfm in [
                "LinBiolinumTB-tlf-ot1",
                "LinBiolinumT-tlf-ot1",
                "LinBiolinumTI-tlf-ot1",
            ] {
                if self.vfs.read_tfm(sans_tfm).is_some() {
                    let _ = self
                        .fonts
                        .shared_font(sans_tfm, Scaled::from_pt_int(10), self.vfs);
                }
            }
        }
        self.eqtb.set_count(LAYOUT_CLASS_REG, flags, true);
        if prof.cls_kind == 1 {
            self.define_simple_macro("thesection", 0, "\\Roman{section}", span);
            self.define_simple_macro("thesubsection", 0, "\\thesection-\\Alph{subsection}", span);
            let mut sec_flags = self.eqtb.count(SECTION_STYLE_REG) & !SECTION_STYLE_IEEE_CONF;
            if cls_lower == "ieeeconf" || has_opt("conference") || has_opt("technote") {
                sec_flags |= SECTION_STYLE_IEEE_CONF;
            }
            self.eqtb.set_count(SECTION_STYLE_REG, sec_flags, true);
        } else {
            self.define_simple_macro("thesection", 0, "\\arabic{section}", span);
            self.define_simple_macro("thesubsection", 0, "\\arabic{section}.\\arabic{subsection}", span);
        }
        self.eqtb
            .set_count(CountReg::STANDARD_CLASS, i32::from(prof.standard), true);

        let is_ieee_draft = prof.cls_kind == 1
            && cls_lower != "ieeeconf"
            && (has_opt("draft") || has_opt("draftcls") || has_opt("draftclsnofoot"));
        self.set_if_bool("if@twoside", twoside);
        self.set_if_bool("ifCLASSOPTIONconference", has_opt("conference"));
        self.set_if_bool("ifCLASSOPTIONcompsoc", has_opt("compsoc"));
        self.set_if_bool("ifCLASSOPTIONpeerreview", has_opt("peerreview"));
        self.set_if_bool("ifCLASSOPTIONcaptionsoff", has_opt("captionsoff"));
        self.set_if_bool("ifCLASSOPTIONdraft", has_opt("draft"));
        self.set_if_bool("ifCLASSOPTIONdraftcls", is_ieee_draft);
        self.set_if_bool("ifCLASSOPTIONdraftclsnofoot", has_opt("draftclsnofoot"));
        self.set_if_bool("ifCLASSOPTIONfinal", !is_ieee_draft);
        self.set_if_bool("ifCLASSOPTIONonecolumn", !twocol);
        self.set_if_bool("ifCLASSOPTIONtwocolumn", twocol);

        self.eqtb
            .set_count(CountReg::COLUMN_COUNT, if twocol { 2 } else { 1 }, true);
        self.apply_latex_class_lengths();
        if prof.cls_kind == 3 {
            self.init_acm_class_state(&opts, span);
        }

        let mut norm_fsize = self.eqtb.font().size_sp;
        let norm_bls: Scaled;

        match prof.layout {
            LayoutRule::StandardClo { book_margins } => {
                self.apply_standard_clo_geometry(twocol, twoside, book_margins);
                norm_bls = self.eqtb.skip(SkipReg::BASELINESKIP).width;
                if matches!(cls_lower.as_str(), "elsarticle" | "elsart") && has_opt("review") {
                    self.set_other_str_macro("baselinestretch", "1.5", true, span);
                    let rev_bls = self.stretch_baselineskip(norm_bls);
                    self.eqtb
                        .set_skip(SkipReg::BASELINESKIP, GlueSpec::fixed(rev_bls), true);
                    self.eqtb.set_skip(
                        SkipReg::LATEX_NORMALBASELINESKIP,
                        GlueSpec::fixed(rev_bls),
                        true,
                    );
                }
            }
            LayoutRule::KomaScript => {
                self.apply_koma_geometry(eff_pt, twocol, twoside);
                norm_bls = self.eqtb.skip(SkipReg::BASELINESKIP).width;
            }
            LayoutRule::IeeeTran => {
                let (nf, nb) = self.apply_ieeetran_geometry(
                    eff_pt,
                    paper,
                    twocol,
                    twoside,
                    has_opt("compsoc"),
                    has_opt("conference"),
                    is_ieee_draft,
                    span,
                );
                norm_fsize = nf;
                norm_bls = nb;
            }
            LayoutRule::Measured(m) => {
                let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                let pt = Scaled::from_pt_f64;
                let tw = pt(m.textwidth);
                let (osm, esm) = match m.margin_h {
                    MarginH::Centered => {
                        let c = Scaled::from_sp((pw.sp() - tw.sp()) / 2) - pt(72.27);
                        (c, c)
                    }
                    MarginH::Fixed { osm, esm } => (pt(osm), pt(esm)),
                };
                let fs = pt(m.footskip);
                let mut pi = pt(m.parindent);
                if matches!(prof.cls_kind, 7 | 8) && (has_opt("times") || (prof.cls_kind == 7 && twocol)) {
                    pi = pt(9.99756);
                }
                let mut bls = pt(m.baselineskip.resolve(eff_pt));
                if prof.cls_kind == 2 && prof.extra_flags == 0 && has_opt("prl") {
                    bls = pt(12.0);
                }
                if (prof.extra_flags & LAYOUT_FLAG_REVTEX_PREPRINT) != 0 {
                    norm_bls = pt(14.0);
                    self.set_other_str_macro("baselinestretch", "1.5", true, span);
                    bls = self.stretch_baselineskip(norm_bls);
                } else {
                    norm_bls = bls;
                }
                let fb = prof.flush_bottom.unwrap_or(twocol || twoside);
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw,
                    th: pt(m.textheight),
                    cs: pt(m.columnsep),
                    osm,
                    esm,
                    tm: pt(m.topmargin),
                    hh: pt(m.headheight),
                    hs: pt(m.headsep),
                    fs,
                    pi,
                    bls,
                    ts: pt(m.topskip),
                    ps: pt(m.parskip),
                    twocol,
                    flush_bottom: fb,
                    zero_origin: false,
                });
            }
        }

        self.record_class_normal_metrics(norm_fsize, norm_bls, span);
        self.apply_nfss_size_and_bls(norm_fsize, norm_bls, true);
        if prof.cls_kind == 1 {
            self.set_latex_display_skips_scoped(i32::from(eff_pt), true);
        }
        self.init_science_journal_class(&cls_lower, &opts, twocol, span);

        if twocol {
            Some(StomachCommand::SetColumns {
                columns: 2,
                spanning_header: false,
            })
        } else {
            None
        }
    }

    /// Exact `size10/11/12.clo` and `bk10/11/12.clo` page geometry in scaled points.
    pub(in crate::vm) fn apply_standard_clo_geometry(
        &mut self,
        twocolumn: bool,
        twoside: bool,
        book_margins: bool,
    ) {
        const PT: i64 = 65_536;
        const INCH_1: i64 = 4_736_286;
        const INCH_1_5: i64 = 7_104_430;
        const INCH_2: i64 = 9_472_573;

        let size = self.base_font_pt.round() as i64;
        let (base_tw, bls, parindent_one, em) = match size {
            11 => (
                360 * PT,
                Scaled::from_pt_f64(13.6).sp() as i64,
                17 * PT,
                Scaled::from_pt_f64(10.95003).sp() as i64,
            ),
            12 => (
                390 * PT,
                Scaled::from_pt_f64(14.5).sp() as i64,
                Scaled::from_pt_f64(17.62482).sp() as i64,
                Scaled::from_pt_f64(11.74988).sp() as i64,
            ),
            _ => (
                345 * PT,
                12 * PT,
                15 * PT,
                Scaled::from_pt_f64(10.00002).sp() as i64,
            ),
        };
        let topskip = size.clamp(10, 12) * PT;
        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH).sp() as i64;
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT).sp() as i64;
        let settopoint = |v: i64| (v / PT) * PT;

        let room = pw - INCH_2;
        let tw = settopoint(if twocolumn {
            (2 * base_tw).min(room)
        } else {
            base_tw.min(room)
        });
        let lines = ((ph - INCH_2 - INCH_1_5) / bls).max(1);
        let th = lines * bls + topskip;

        let rem_w = pw - tw;
        let side = if twoside {
            // `.4\@tempdima` using TeX's `round_decimals("4") = 26214 / 65536`.
            (rem_w * 26_214) / 65_536 - INCH_1
        } else {
            rem_w / 2 - INCH_1
        };
        let oddsidemargin = settopoint(side);
        let evensidemargin = settopoint(pw - INCH_2 - tw - oddsidemargin);

        let (headheight, headsep, footskip) = if book_margins {
            match size {
                11 => (
                    12 * PT,
                    Scaled::from_pt_f64(19.87425).sp() as i64,
                    Scaled::from_pt_f64(27.4626).sp() as i64,
                ),
                12 => (12 * PT, Scaled::from_pt_f64(19.87425).sp() as i64, 30 * PT),
                _ => (
                    12 * PT,
                    Scaled::from_pt_f64(18.06749).sp() as i64,
                    Scaled::from_pt_f64(25.29449).sp() as i64,
                ),
            }
        } else {
            (12 * PT, 25 * PT, 30 * PT)
        };
        let mut topmargin = ph - INCH_2 - headheight - headsep - th - footskip;
        topmargin -= topmargin / 2;
        let topmargin = settopoint(topmargin);
        let colsep = 10 * PT;

        let sc = |v: i64| Scaled::from_sp(v.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
        self.write_resolved_page_box(&ResolvedPageBox {
            tw: sc(tw),
            th: sc(th),
            cs: sc(colsep),
            osm: sc(oddsidemargin),
            esm: sc(evensidemargin),
            tm: sc(topmargin),
            hh: sc(headheight),
            hs: sc(headsep),
            fs: sc(footskip),
            pi: sc(if twocolumn { em } else { parindent_one }),
            bls: sc(bls),
            ts: sc(topskip),
            ps: Scaled::ZERO,
            twocol: twocolumn,
            flush_bottom: twocolumn || twoside,
            zero_origin: false,
        });
    }

    fn apply_koma_geometry(&mut self, eff_pt: u8, twocol: bool, twoside: bool) {
        let pt = Scaled::from_pt_f64;
        let (tw, th, osm, tm, hh, hs, fs, pi, bls, ts) = match eff_pt {
            10 => (
                373.44246, 538.0, 39.76274, 0.36087, 15.0, 18.0, 42.0, 10.00002, 12.0, 10.0,
            ),
            12 => (
                448.13095, 635.5, 2.4185, -41.72441, 18.125, 21.75, 50.75, 11.74988, 14.5, 12.0,
            ),
            _ => (
                418.25555, 595.80026, 17.3562, -25.16531, 17.0, 20.40001, 47.6, 10.95003, 13.6, 11.0,
            ),
        };
        self.write_resolved_page_box(&ResolvedPageBox {
            tw: pt(tw),
            th: pt(th),
            cs: pt(10.0),
            osm: pt(osm),
            esm: pt(osm),
            tm: pt(tm),
            hh: pt(hh),
            hs: pt(hs),
            fs: pt(fs),
            pi: pt(pi),
            bls: pt(bls),
            ts: pt(ts),
            ps: Scaled::ZERO,
            twocol,
            flush_bottom: twocol || twoside,
            zero_origin: false,
        });
    }

    /// Exact `IEEEtran.cls` V1.8b geometry and spacing across `journal`/`conference`, `compsoc`,
    /// `letterpaper`/`a4paper`/`cspaper`, `onecolumn`/`twocolumn`, `9pt..12pt`, and
    /// `draft`/`draftcls`/`draftclsnofoot` (`\def\baselinestretch{1.5}` + 1in margins).
    #[allow(clippy::too_many_arguments)]
    fn apply_ieeetran_geometry(
        &mut self,
        eff_pt: u8,
        paper: PaperKind,
        twocol: bool,
        twoside: bool,
        compsoc: bool,
        conference: bool,
        is_draft: bool,
        span: SourceSpan,
    ) -> (Scaled, Scaled) {
        let pt = Scaled::from_pt_f64;
        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);

        let (norm_fsize_pt, unity_bls_pt, pi_pt) = if compsoc && conference {
            match eff_pt {
                9 => (9.03374, 10.8405, 13.5506),
                11 => (11.04124, 13.2495, 16.56186),
                12 => (12.045, 14.45398, 18.06749),
                _ => (10.03749, 11.24199, 15.05623),
            }
        } else if compsoc {
            match eff_pt {
                9 => (9.03374, 10.8405, 13.5506),
                11 => (11.04124, 13.2495, 16.56186),
                12 => (12.045, 14.45398, 18.06749),
                _ => (9.53561, 11.58327, 14.30342),
            }
        } else {
            match eff_pt {
                9 => (9.0, 11.0476, 9.0),
                11 => (11.0, 13.3846, 11.0),
                12 => (12.0, 13.92, 12.0),
                _ => (10.0, 12.0, 10.0),
            }
        };

        let norm_fsize = pt(norm_fsize_pt);
        let norm_bls = pt(unity_bls_pt);
        let mut fk = self.eqtb.font();
        fk.size_sp = norm_fsize;
        self.eqtb.set_font(fk, true);

        if is_draft {
            self.set_other_str_macro("baselinestretch", "1.5", true, span);
        }
        let eff_bls = self.stretch_baselineskip(norm_bls);
        let ts = norm_bls;
        let hh = pt(12.0);
        let cs = if compsoc && conference {
            pt(18.06749)
        } else if compsoc {
            pt(12.045)
        } else {
            pt(12.0)
        };

        let (tw, osm, esm, th, tm, hs, fs) = if is_draft {
            // `IEEEtran.cls` `\ifCLASSOPTIONdraftcls`: 1in margins all around on any paper,
            // quantized to an integer number of lines at `1.5 * unity_bls`.
            let one_in = Scaled::from_sp(4_736_286);
            let tw_d = (pw - one_in - one_in).max(pt(72.0));
            let (th_pt, tm_pt, hs_pt, fs_pt) = if compsoc {
                match eff_pt {
                    11 => (649.22508, -23.48055, 7.75482, 21.96794),
                    12 => (643.20209, -21.56313, 8.45543, 23.45547),
                    _ => (654.45432, -24.51826, 6.69788, 19.1765),
                }
            } else {
                match (paper, eff_pt) {
                    (PaperKind::A4, 11) => (695.99883, -43.42218, 29.4672, 42.36324),
                    (PaperKind::A4, 12) => (702.95966, -45.24966, 27.77231, 40.75226),
                    (PaperKind::A4, _) => (696.0, -43.8815, 30.39247, 41.79567),
                    (PaperKind::CsPaper, 12) => (640.31969, -46.62576, 26.39622, 39.37616),
                    (PaperKind::CsPaper, _) => (642.0, -47.41759, 26.85638, 38.25958),
                    (_, 9) => (657.33264, -46.75085, 27.80753, 38.70982),
                    (_, 11) => (655.84505, -45.90295, 26.98643, 39.88246),
                    (_, 12) => (661.19968, -47.32889, 25.6931, 38.67303),
                    _ => {
                        if (ph.to_pt_f64() - 794.97).abs() > 1.0 {
                            let target = (ph - one_in - one_in).sp().max(65_536) as i64;
                            let lines = ((target - ts.sp() as i64) / eff_bls.sp().max(1) as i64).max(1);
                            let q_th = lines * eff_bls.sp() as i64 + ts.sp() as i64;
                            (q_th as f64 / 65_536.0, -47.40071, 26.87326, 38.27646)
                        } else {
                            (660.0, -47.40071, 26.87326, 38.27646)
                        }
                    }
                }
            };
            (tw_d, Scaled::ZERO, Scaled::ZERO, pt(th_pt), pt(tm_pt), pt(hs_pt), pt(fs_pt))
        } else if compsoc && conference {
            // 0.75in side margins (`osm = esm = -0.25in = -18.06749pt`), 1in top/bottom margins.
            let margin_075 = pt(54.2025);
            let tw_c = (pw - margin_075 - margin_075).max(pt(72.0));
            let osm_c = pt(-18.06749);
            let (th_pt, tm_pt, hs_pt, fs_pt) = match (paper, eff_pt) {
                (PaperKind::CsPaper, _) => (629.55139, -44.49448, 30.54504, 41.18797),
                (PaperKind::A4, _) => (708.24532, -47.13187, 27.90765, 38.55058),
                (_, 9) => (650.43, -45.07567, 29.69482, 40.38948),
                (_, 11) => (649.22533, -44.2809, 28.75108, 41.51021),
                (_, 12) => (650.42908, -44.50267, 27.99535, 41.50574),
                _ => (652.03537, -45.59859, 29.44092, 40.08385),
            };
            (tw_c, osm_c, osm_c, pt(th_pt), pt(tm_pt), pt(hs_pt), pt(fs_pt))
        } else if compsoc {
            // `compsoc` journal: `7in + 12bp = 517.935pt` centered horizontally; `9.75in` height
            // (`0.5in` top margin on `cspaper`, `24.675mm` on `a4paper`, `0.625in` on `letterpaper`).
            let tw_j = pt(517.935);
            let c = Scaled::from_sp((pw.sp() - tw_j.sp()) / 2) - pt(72.27);
            let (th_pt, tm_letter, hs_pt, fs_pt) = match eff_pt {
                9 => (704.63249, -48.99005, 6.34756, 18.2922),
                11 => (702.22331, -49.97966, 7.75482, 21.96794),
                12 => (708.245, -54.08456, 8.45543, 23.45547),
                _ => (706.5793, -50.58076, 6.69788, 19.1765),
            };
            let tm_adj = match paper {
                PaperKind::CsPaper => -9.03375,
                PaperKind::A4 => 25.03843,
                _ => 0.0,
            };
            (tw_j, c, c, pt(th_pt), pt(tm_letter + tm_adj), pt(hs_pt), pt(fs_pt))
        } else if conference {
            let tw_c = pt(516.0);
            let c = Scaled::from_sp((pw.sp() - tw_c.sp()) / 2) - pt(72.27);
            let (th_pt, tm_pt, hs_pt, mut fs_pt) = match eff_pt {
                9 => (673.90405, -56.18237, 18.37599, 39.85565),
                11 => (669.22989, -54.67984, 18.20955, 41.96693),
                12 => (668.15991, -54.41234, 18.60963, 42.27637),
                _ => (672.0, -55.70636, 18.56761, 40.5821),
            };
            if paper == PaperKind::A4 {
                fs_pt = 65.62053;
            } else if paper == PaperKind::CsPaper {
                fs_pt -= 9.03375;
            }
            (tw_c, c, c, pt(th_pt), pt(tm_pt), pt(hs_pt), pt(fs_pt))
        } else {
            let tw_j = pt(516.0);
            let c = Scaled::from_sp((pw.sp() - tw_j.sp()) / 2) - pt(72.27);
            let (th_pt, tm_pt, hs_pt, mut fs_pt) = match eff_pt {
                9 => (695.99927, -52.93181, 21.62657, 25.55748),
                11 => (695.99908, -52.59776, 20.29163, 26.50026),
                12 => (695.99991, -52.59796, 20.42401, 26.542),
                _ => (696.0, -52.93199, 21.342, 25.80774),
            };
            if paper == PaperKind::A4 {
                fs_pt += 25.03842;
            } else if paper == PaperKind::CsPaper {
                fs_pt -= 9.03375;
            }
            (tw_j, c, c, pt(th_pt), pt(tm_pt), pt(hs_pt), pt(fs_pt))
        };

        self.write_resolved_page_box(&ResolvedPageBox {
            tw,
            th,
            cs,
            osm,
            esm,
            tm,
            hh,
            hs,
            fs,
            pi: pt(pi_pt),
            bls: eff_bls,
            ts,
            ps: Scaled::ZERO,
            twocol,
            flush_bottom: twocol || twoside,
            zero_origin: false,
        });

        (norm_fsize, norm_bls)
    }

    fn parse_geom_dimen(&self, raw: &str) -> Option<Scaled> {
        let s = raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
        if s.is_empty() || s == "*" || !s.bytes().any(|b| b.is_ascii_digit() || b == b'\\') {
            return None;
        }
        Some(self.parse_dimen_from_str(s))
    }

    fn parse_geom_scale(raw: &str) -> Option<String> {
        let s = raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
        let v = s.parse::<f64>().ok()?;
        let clamped = v.clamp(0.1, 0.99);
        Some(format!("{clamped}"))
    }

    fn parse_geom_ratio(raw: &str) -> Option<(i64, i64)> {
        let s = raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
        let (a, b) = s.split_once(':')?;
        let ra = a.trim().parse::<i64>().ok()?;
        let rb = b.trim().parse::<i64>().ok()?;
        if ra > 0 && rb > 0 {
            Some((ra, rb))
        } else {
            None
        }
    }

    fn parse_geom_bool(val: Option<&str>) -> bool {
        match val {
            None => true,
            Some(v) => {
                let s = v.trim().trim_matches(|c| c == '{' || c == '}').trim();
                !matches!(s.to_ascii_lowercase().as_str(), "false" | "no" | "0" | "off")
            }
        }
    }

    /// Execute `\usepackage[opts]{geometry}` (`reset = true`) or `\geometry{opts}` (`reset = false`).
    pub(in crate::vm) fn apply_geometry_options(&mut self, opts_str: &str, reset: bool, span: SourceSpan) {
        let mut st = if reset {
            GeometryState::default()
        } else {
            self.interner
                .lookup(GEOM_STATE_MACRO)
                .and_then(|id| match self.eqtb.cs(id) {
                    CsBinding::Macro(mid) => {
                        let body = self.macros.get(mid).body.clone();
                        Some(GeometryState::decode(&self.tokens_to_plain_text(&body)))
                    }
                    _ => None,
                })
                .unwrap_or_default()
        };

        let items = split_top_level_commas(opts_str);

        // Pass 1: paper size and orientation so subsequent `<factor>\paperwidth` options see the new paper.
        let mut explicit_paper: Option<(Scaled, Scaled)> = None;
        let mut explicit_pw: Option<Scaled> = None;
        let mut explicit_ph: Option<Scaled> = None;
        for raw_item in &items {
            let item = raw_item.trim();
            if item.is_empty() {
                continue;
            }
            if let Some((k_raw, v_raw)) = item.split_once('=') {
                let k = k_raw.trim().to_ascii_lowercase();
                let inner = v_raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
                match k.as_str() {
                    "paper" | "papername" => {
                        let pk = match inner.to_ascii_lowercase().as_str() {
                            "a4paper" => Some(PaperKind::A4),
                            "letterpaper" => Some(PaperKind::Letter),
                            "cspaper" => Some(PaperKind::CsPaper),
                            "a5paper" => Some(PaperKind::A5),
                            "b5paper" => Some(PaperKind::B5),
                            "legalpaper" => Some(PaperKind::Legal),
                            "executivepaper" => Some(PaperKind::Executive),
                            _ => None,
                        };
                        if let Some(p) = pk {
                            let (w, h) = p.dimensions_pt();
                            explicit_paper = Some((Scaled::from_pt_f64(w), Scaled::from_pt_f64(h)));
                        }
                    }
                    "papersize" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let (Some(w), Some(h)) = (self.parse_geom_dimen(a), self.parse_geom_dimen(b)) {
                                explicit_paper = Some((w, h));
                            }
                        } else if let Some(w) = self.parse_geom_dimen(inner) {
                            explicit_paper = Some((w, w));
                        }
                    }
                    "paperwidth" => explicit_pw = self.parse_geom_dimen(inner),
                    "paperheight" => explicit_ph = self.parse_geom_dimen(inner),
                    "landscape" => st.landscape = Some(Self::parse_geom_bool(Some(inner))),
                    "portrait" => st.landscape = Some(!Self::parse_geom_bool(Some(inner))),
                    "pass" => st.pass = Self::parse_geom_bool(Some(inner)),
                    _ => {}
                }
            } else {
                match item.to_ascii_lowercase().as_str() {
                    "a4paper" => {
                        let (w, h) = PaperKind::A4.dimensions_pt();
                        explicit_paper = Some((Scaled::from_pt_f64(w), Scaled::from_pt_f64(h)));
                    }
                    "letterpaper" => {
                        let (w, h) = PaperKind::Letter.dimensions_pt();
                        explicit_paper = Some((Scaled::from_pt_f64(w), Scaled::from_pt_f64(h)));
                    }
                    "cspaper" => {
                        let (w, h) = PaperKind::CsPaper.dimensions_pt();
                        explicit_paper = Some((Scaled::from_pt_f64(w), Scaled::from_pt_f64(h)));
                    }
                    "a5paper" => {
                        let (w, h) = PaperKind::A5.dimensions_pt();
                        explicit_paper = Some((Scaled::from_pt_f64(w), Scaled::from_pt_f64(h)));
                    }
                    "b5paper" => {
                        let (w, h) = PaperKind::B5.dimensions_pt();
                        explicit_paper = Some((Scaled::from_pt_f64(w), Scaled::from_pt_f64(h)));
                    }
                    "legalpaper" => {
                        let (w, h) = PaperKind::Legal.dimensions_pt();
                        explicit_paper = Some((Scaled::from_pt_f64(w), Scaled::from_pt_f64(h)));
                    }
                    "executivepaper" => {
                        let (w, h) = PaperKind::Executive.dimensions_pt();
                        explicit_paper = Some((Scaled::from_pt_f64(w), Scaled::from_pt_f64(h)));
                    }
                    "landscape" => st.landscape = Some(true),
                    "portrait" => st.landscape = Some(false),
                    "pass" => st.pass = true,
                    _ => {}
                }
            }
        }

        if st.pass {
            let encoded = st.encode();
            self.define_simple_macro(GEOM_STATE_MACRO, 0, &encoded, span);
            return;
        }

        if let Some((w, h)) = explicit_paper {
            self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, w, true);
            self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, h, true);
        }
        if let Some(w) = explicit_pw {
            self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, w, true);
        }
        if let Some(h) = explicit_ph {
            self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, h, true);
        }
        if let Some(land) = st.landscape {
            let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
            let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
            if (land && pw < ph) || (!land && pw > ph) {
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, ph, true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pw, true);
            }
        }

        // Pass 2: margins, body, flags, and ratios.
        for raw_item in &items {
            let item = raw_item.trim();
            if item.is_empty() {
                continue;
            }
            if let Some((k_raw, v_raw)) = item.split_once('=') {
                let k = k_raw.trim().to_ascii_lowercase();
                let inner = v_raw.trim().trim_matches(|c| c == '{' || c == '}').trim();
                match k.as_str() {
                    "margin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Some(hm) = self.parse_geom_dimen(a) {
                                st.lmargin = Some(hm);
                                st.rmargin = Some(hm);
                            }
                            if let Some(vm) = self.parse_geom_dimen(b) {
                                st.tmargin = Some(vm);
                                st.bmargin = Some(vm);
                            }
                        } else if let Some(m) = self.parse_geom_dimen(inner) {
                            st.lmargin = Some(m);
                            st.rmargin = Some(m);
                            st.tmargin = Some(m);
                            st.bmargin = Some(m);
                        }
                    }
                    "hmargin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if a.trim() != "*" {
                                st.lmargin = self.parse_geom_dimen(a);
                            }
                            if b.trim() != "*" {
                                st.rmargin = self.parse_geom_dimen(b);
                            }
                        } else if let Some(m) = self.parse_geom_dimen(inner) {
                            st.lmargin = Some(m);
                            st.rmargin = Some(m);
                        }
                    }
                    "vmargin" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if a.trim() != "*" {
                                st.tmargin = self.parse_geom_dimen(a);
                            }
                            if b.trim() != "*" {
                                st.bmargin = self.parse_geom_dimen(b);
                            }
                        } else if let Some(m) = self.parse_geom_dimen(inner) {
                            st.tmargin = Some(m);
                            st.bmargin = Some(m);
                        }
                    }
                    "left" | "lmargin" | "inner" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.lmargin = Some(d);
                        }
                    }
                    "right" | "rmargin" | "outer" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.rmargin = Some(d);
                        }
                    }
                    "top" | "tmargin" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.tmargin = Some(d);
                        }
                    }
                    "bottom" | "bmargin" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.bmargin = Some(d);
                        }
                    }
                    "width" | "totalwidth" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.hbody = true;
                            st.width = Some(d);
                            st.textwidth = None;
                        }
                    }
                    "textwidth" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.hbody = true;
                            st.textwidth = Some(d);
                        }
                    }
                    "height" | "totalheight" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.vbody = true;
                            st.height = Some(d);
                            st.textheight = None;
                        }
                    }
                    "textheight" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.vbody = true;
                            st.textheight = Some(d);
                        }
                    }
                    "lines" => {
                        if let Ok(n) = inner.parse::<i32>() {
                            if n > 0 {
                                st.vbody = true;
                                st.lines = Some(n);
                            }
                        }
                    }
                    "total" | "body" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Some(w) = self.parse_geom_dimen(a) {
                                st.hbody = true;
                                st.width = Some(w);
                                st.textwidth = None;
                            }
                            if let Some(h) = self.parse_geom_dimen(b) {
                                st.vbody = true;
                                st.height = Some(h);
                                st.textheight = None;
                            }
                        }
                    }
                    "scale" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            if let Some(sx) = Self::parse_geom_scale(a) {
                                st.hbody = true;
                                st.hscale = Some(sx);
                                st.width = None;
                                st.textwidth = None;
                            }
                            if let Some(sy) = Self::parse_geom_scale(b) {
                                st.vbody = true;
                                st.vscale = Some(sy);
                                st.height = None;
                                st.textheight = None;
                            }
                        } else if let Some(sc) = Self::parse_geom_scale(inner) {
                            st.hbody = true;
                            st.vbody = true;
                            st.hscale = Some(sc.clone());
                            st.vscale = Some(sc);
                            st.width = None;
                            st.textwidth = None;
                            st.height = None;
                            st.textheight = None;
                        }
                    }
                    "hscale" => {
                        if let Some(sx) = Self::parse_geom_scale(inner) {
                            st.hbody = true;
                            st.hscale = Some(sx);
                            st.width = None;
                            st.textwidth = None;
                        }
                    }
                    "vscale" => {
                        if let Some(sy) = Self::parse_geom_scale(inner) {
                            st.vbody = true;
                            st.vscale = Some(sy);
                            st.height = None;
                            st.textheight = None;
                        }
                    }
                    "includehead" => st.includehead = Self::parse_geom_bool(Some(inner)),
                    "includefoot" => st.includefoot = Self::parse_geom_bool(Some(inner)),
                    "includeheadfoot" => {
                        let b = Self::parse_geom_bool(Some(inner));
                        st.includehead = b;
                        st.includefoot = b;
                    }
                    "ignorehead" => st.includehead = !Self::parse_geom_bool(Some(inner)),
                    "ignorefoot" => st.includefoot = !Self::parse_geom_bool(Some(inner)),
                    "ignoreheadfoot" => {
                        let b = !Self::parse_geom_bool(Some(inner));
                        st.includehead = b;
                        st.includefoot = b;
                    }
                    "heightrounded" => st.heightrounded = Self::parse_geom_bool(Some(inner)),
                    "twoside" => st.twoside = Some(Self::parse_geom_bool(Some(inner))),
                    "bindingoffset" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            st.bindingoffset = d;
                        }
                    }
                    "hmarginratio" => st.hmarginratio = Self::parse_geom_ratio(inner),
                    "vmarginratio" => st.vmarginratio = Self::parse_geom_ratio(inner),
                    "marginratio" => {
                        if let Some((a, b)) = inner.split_once(',') {
                            st.hmarginratio = Self::parse_geom_ratio(a);
                            st.vmarginratio = Self::parse_geom_ratio(b);
                        } else {
                            let r = Self::parse_geom_ratio(inner);
                            st.hmarginratio = r;
                            st.vmarginratio = r;
                        }
                    }
                    "headheight" | "head" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            self.eqtb.set_dimen(DimenReg::LATEX_HEADHEIGHT, d, true);
                        }
                    }
                    "headsep" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            self.eqtb.set_dimen(DimenReg::LATEX_HEADSEP, d, true);
                        }
                    }
                    "footskip" | "foot" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            self.eqtb.set_dimen(DimenReg::LATEX_FOOTSKIP, d, true);
                        }
                    }
                    "columnsep" => {
                        if let Some(d) = self.parse_geom_dimen(inner) {
                            self.eqtb.set_dimen(DimenReg::COLUMN_SEP, d, true);
                        }
                    }
                    _ => {}
                }
            } else {
                match item.to_ascii_lowercase().as_str() {
                    "includehead" => st.includehead = true,
                    "includefoot" => st.includefoot = true,
                    "includeheadfoot" => {
                        st.includehead = true;
                        st.includefoot = true;
                    }
                    "ignorehead" => st.includehead = false,
                    "ignorefoot" => st.includefoot = false,
                    "ignoreheadfoot" => {
                        st.includehead = false;
                        st.includefoot = false;
                    }
                    "heightrounded" => st.heightrounded = true,
                    "twoside" => st.twoside = Some(true),
                    "oneside" => st.twoside = Some(false),
                    "centering" => {
                        st.hmarginratio = Some((1, 1));
                        st.vmarginratio = Some((1, 1));
                    }
                    _ => {}
                }
            }
        }

        // Execute `\Gm@@process` + `\Gm@detall` + `\Gm@clean` faithfully in scaled points.
        let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
        let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
        let layout_w = pw - st.bindingoffset;
        let layout_h = ph;
        let hh = self.eqtb.dimen(DimenReg::LATEX_HEADHEIGHT);
        let hs = self.eqtb.dimen(DimenReg::LATEX_HEADSEP);
        let fs = self.eqtb.dimen(DimenReg::LATEX_FOOTSKIP);
        let bls = self.eqtb.skip(SkipReg::BASELINESKIP).width;
        let ts = self.eqtb.skip(SkipReg::TOPSKIP).width;

        let class_flags = self.eqtb.count(LAYOUT_CLASS_REG);
        let twoside = st.twoside.unwrap_or((class_flags & LAYOUT_FLAG_TWOSIDE) != 0);

        // `\Gm@adjustbody`
        let hbody_val: Option<Scaled> = if st.hbody {
            if let Some(tw) = st.textwidth {
                Some(tw)
            } else if let Some(w) = st.width {
                Some(w)
            } else {
                let sc = st.hscale.as_deref().unwrap_or("0.7");
                Some(self.scale_dimen_by_decimal(layout_w, sc))
            }
        } else {
            None
        };

        let vbody_val: Option<Scaled> = if st.vbody {
            let mut th_opt = st.textheight;
            if let Some(ln) = st.lines {
                th_opt = Some(Scaled::from_sp(
                    ((ln - 1) as i64 * bls.sp() as i64 + ts.sp() as i64) as i32,
                ));
            }
            if let Some(mut th) = th_opt {
                if st.includehead {
                    th += hh + hs;
                }
                if st.includefoot {
                    th += fs;
                }
                Some(th)
            } else if let Some(h) = st.height {
                Some(h)
            } else {
                let sc = st.vscale.as_deref().unwrap_or("0.7");
                Some(self.scale_dimen_by_decimal(layout_h, sc))
            }
        } else {
            None
        };

        let def_w = self.scale_dimen_by_decimal(layout_w, "0.7");
        let def_h = self.scale_dimen_by_decimal(layout_h, "0.7");
        let dm_h = if twoside { (2i64, 3i64) } else { (1i64, 1i64) };
        let dm_v = (2i64, 3i64);

        let (cnth, gm_width, gm_lmargin, gm_rmargin) =
            Self::gm_detall(layout_w, def_w, st.lmargin, hbody_val, st.rmargin, st.hmarginratio, dm_h);
        let (cntv, gm_height, gm_tmargin, _gm_bmargin) =
            Self::gm_detall(layout_h, def_h, st.tmargin, vbody_val, st.bmargin, st.vmarginratio, dm_v);

        // `1 true in` in `geometry.sty` (`4_736_286 sp`).
        let one_in = Scaled::from_sp(4_736_286);
        let mut textwidth = gm_width;
        let mut textheight = gm_height;
        let oddsidemargin = gm_lmargin - one_in + st.bindingoffset;
        let evensidemargin = if twoside {
            gm_rmargin - one_in
        } else {
            oddsidemargin
        };
        let mut topmargin = gm_tmargin - one_in;
        if st.includehead {
            textheight -= hh + hs;
        } else {
            topmargin -= hh + hs;
        }
        if st.includefoot {
            textheight -= fs;
        }
        if st.heightrounded && bls.sp() > 0 {
            let mut rem = textheight.sp() as i64 - ts.sp() as i64;
            let b = bls.sp() as i64;
            let mut cnt = rem / b;
            rem -= cnt * b;
            if 2 * rem > b {
                cnt += 1;
            }
            textheight = Scaled::from_sp((cnt * b + ts.sp() as i64) as i32);
        }

        if textwidth.sp() <= 0 {
            textwidth = Scaled::from_pt_int(72);
        }
        if textheight.sp() <= 0 {
            textheight = Scaled::from_pt_int(72);
        }

        let cols = self.eqtb.count(CountReg::COLUMN_COUNT);
        let cs = self.eqtb.dimen(DimenReg::COLUMN_SEP);
        let col_w = if cols >= 2 {
            Scaled::from_sp(((textwidth - cs).sp()).max(1) / 2)
        } else {
            textwidth
        };
        let pt_72_27 = Scaled::from_pt_f64(72.27);
        let hoff = (pt_72_27 + oddsidemargin).max(Scaled::from_pt_int(8));
        let voff = (pt_72_27 + topmargin + hh + hs).max(Scaled::from_pt_int(8));

        self.eqtb.set_dimen(DimenReg::FULL_TEXTWIDTH, textwidth, true);
        self.eqtb.set_dimen(DimenReg::HSIZE, col_w, true);
        self.eqtb.set_dimen(DimenReg::COLUMNWIDTH, col_w, true);
        self.eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, col_w, true);
        self.eqtb
            .set_skip(SkipReg::LATEX_HEADWIDTH, GlueSpec::fixed(textwidth), true);
        self.eqtb.set_dimen(DimenReg::LATEX_FBWIDTH, textwidth, true);
        self.eqtb.set_dimen(DimenReg::VSIZE, textheight, true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_ODDSIDEMARGIN, oddsidemargin, true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_EVENSIDEMARGIN, evensidemargin, true);
        self.eqtb
            .set_dimen(DimenReg::LATEX_TOPMARGIN, topmargin, true);
        self.eqtb.set_dimen(DimenReg::HOFFSET, hoff, true);
        self.eqtb.set_dimen(DimenReg::VOFFSET, voff, true);

        let mut next_flags = (class_flags | LAYOUT_FLAG_CUSTOM_GEOM | LAYOUT_FLAG_LATEX_DOC)
            & !LAYOUT_FLAG_ZERO_ORIGIN;
        if twoside {
            next_flags |= LAYOUT_FLAG_TWOSIDE;
        } else {
            next_flags &= !LAYOUT_FLAG_TWOSIDE;
        }
        self.eqtb.set_count(LAYOUT_CLASS_REG, next_flags, true);
        self.set_if_bool("if@twoside", twoside);

        // `\Gm@clean`: retain only the user-specified constraints for subsequent `\geometry{...}`.
        if cnth < 4 {
            st.lmargin = None;
        }
        if (cnth & 1) == 0 {
            st.rmargin = None;
        }
        if !st.hbody {
            st.hscale = None;
            st.width = None;
            st.textwidth = None;
        }
        if cntv < 4 {
            st.tmargin = None;
        }
        if (cntv & 1) == 0 {
            st.bmargin = None;
        }
        if !st.vbody {
            st.vscale = None;
            st.height = None;
            st.textheight = None;
            st.lines = None;
        }
        let encoded = st.encode();
        self.define_simple_macro(GEOM_STATE_MACRO, 0, &encoded, span);
    }

    pub(in crate::vm) fn scale_dimen_by_decimal(&self, base: Scaled, factor_str: &str) -> Scaled {
        let bytes = factor_str.trim().as_bytes();
        let mut idx = 0usize;
        let mut neg = false;
        while idx < bytes.len() && matches!(bytes[idx], b'+' | b'-' | b' ') {
            if bytes[idx] == b'-' {
                neg = !neg;
            }
            idx += 1;
        }
        let mut ip: i32 = 0;
        while idx < bytes.len() && bytes[idx].is_ascii_digit() {
            ip = ip.saturating_mul(10).saturating_add((bytes[idx] - b'0') as i32);
            idx += 1;
        }
        let mut digs = [0u8; 17];
        let mut k = 0usize;
        if idx < bytes.len() && matches!(bytes[idx], b'.' | b',') {
            idx += 1;
            while idx < bytes.len() && bytes[idx].is_ascii_digit() {
                if k < 17 {
                    digs[k] = bytes[idx] - b'0';
                    k += 1;
                }
                idx += 1;
            }
        }
        let f = ferritex_core::scaled::round_decimals(&digs[..k]);
        let frac = ferritex_core::scaled::xn_over_d(base.sp(), f, 0o200000).map_or(0, |x| x.0);
        let raw = ferritex_core::scaled::nx_plus_y(ip, base.sp(), frac)
            .unwrap_or(Scaled::MAX_DIMEN.sp());
        Scaled::from_sp(if neg { -raw } else { raw })
    }

    /// Exact port of `geometry.sty`'s `\Gm@detall` (`0..=7` bitmask of `(l, body, r)`).
    fn gm_detall(
        layout: Scaled,
        def_body: Scaled,
        l_opt: Option<Scaled>,
        body_opt: Option<Scaled>,
        r_opt: Option<Scaled>,
        explicit_ratio: Option<(i64, i64)>,
        default_ratio: (i64, i64),
    ) -> (u8, Scaled, Scaled, Scaled) {
        let mask = (if l_opt.is_some() { 4 } else { 0 })
            | (if body_opt.is_some() { 2 } else { 0 })
            | (if r_opt.is_some() { 1 } else { 0 });
        let (ra, rb) = explicit_ratio.unwrap_or(default_ratio);
        let split_rem = |body: Scaled| -> (Scaled, Scaled) {
            let rem = layout.sp() as i64 - body.sp() as i64;
            let first = (rem / (ra + rb)) * ra;
            let second = rem - first;
            (Scaled::from_sp(first as i32), Scaled::from_sp(second as i32))
        };
        let (w, l, r) = match mask {
            0 => {
                let (a, b) = split_rem(def_body);
                (def_body, a, b)
            }
            1 => {
                let r = r_opt.unwrap();
                let l = if let Some((ea, eb)) = explicit_ratio {
                    Scaled::from_sp(((r.sp() as i64 * ea) / eb) as i32)
                } else {
                    split_rem(def_body).0
                };
                (layout - l - r, l, r)
            }
            2 => {
                let w = body_opt.unwrap();
                let (l, r) = split_rem(w);
                (w, l, r)
            }
            3 => {
                let w = body_opt.unwrap();
                let r = r_opt.unwrap();
                (w, layout - w - r, r)
            }
            4 => {
                let l = l_opt.unwrap();
                // Note `geometry.sty`: `\Gm@detiiandiii{#2}{#4}{#3}` puts `rmargin`/`bmargin` first!
                let r = if let Some((ea, eb)) = explicit_ratio {
                    Scaled::from_sp(((l.sp() as i64 * eb) / ea) as i32)
                } else {
                    split_rem(def_body).0
                };
                (layout - l - r, l, r)
            }
            5 | 7 => {
                let l = l_opt.unwrap();
                let r = r_opt.unwrap();
                (layout - l - r, l, r)
            }
            6 => {
                let l = l_opt.unwrap();
                let w = body_opt.unwrap();
                (w, l, layout - l - w)
            }
            _ => unreachable!(),
        };
        (mask, w, l, r)
    }

    /// Returns `true` if `pkg_lower` is a layout/spacing package handled natively here (so
    /// `prim_use_package` suppresses any unsupported-package warning even for uppercase names
    /// like `INTERSPEECH2020`), and sets `switched_twocol` when the package switches to 2-column.
    pub(in crate::vm) fn apply_package_geometry(
        &mut self,
        pkg_lower: &str,
        opts_str: &str,
        switched_twocol: &mut bool,
        span: SourceSpan,
    ) -> bool {
        let has_opt = |needle: &str| {
            split_top_level_commas(opts_str)
                .into_iter()
                .any(|tok| tok.trim().eq_ignore_ascii_case(needle))
        };
        let pt = Scaled::from_pt_f64;
        let cur_bls = self.eqtb.skip(SkipReg::BASELINESKIP).width;
        let cur_ts = self.eqtb.skip(SkipReg::TOPSKIP).width;
        let cur_pi = self.eqtb.dimen(DimenReg::PARINDENT);
        let cur_hh = self.eqtb.dimen(DimenReg::LATEX_HEADHEIGHT);
        let cur_hs = self.eqtb.dimen(DimenReg::LATEX_HEADSEP);
        let cur_fs = self.eqtb.dimen(DimenReg::LATEX_FOOTSKIP);
        let cur_cs = self.eqtb.dimen(DimenReg::COLUMN_SEP);
        let cur_twocol = self.eqtb.count(CountReg::COLUMN_COUNT) >= 2;
        let cur_fb = self.eqtb.count(CountReg::FLUSH_BOTTOM) != 0;

        let mark_custom = |vm: &mut Self, times: bool, zero_origin: bool, non_standard: bool| {
            let mut f = (vm.eqtb.count(LAYOUT_CLASS_REG)
                | LAYOUT_FLAG_CUSTOM_GEOM
                | LAYOUT_FLAG_LATEX_DOC)
                & !LAYOUT_FLAG_ZERO_ORIGIN;
            if times {
                f |= LAYOUT_FLAG_TIMES_FONT;
                vm.fonts.activate_times_virtual_fonts(vm.vfs);
            }
            if zero_origin {
                f |= LAYOUT_FLAG_ZERO_ORIGIN;
            }
            vm.eqtb.set_count(LAYOUT_CLASS_REG, f, true);
            if non_standard {
                vm.eqtb.set_count(CountReg::STANDARD_CLASS, 0, true);
            }
        };

        let handled = match pkg_lower {
            "geometry" => {
                self.apply_geometry_options(opts_str, true, span);
                true
            }
            "fullpage" => {
                let pw = self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH);
                let ph = self.eqtb.dimen(DimenReg::PDF_PAGE_HEIGHT);
                let m = if has_opt("cm") { pt(42.67913) } else { pt(72.27) };
                let headings = has_opt("headings") || has_opt("myheadings");
                let (hh, hs) = if headings {
                    (cur_hh, cur_hs)
                } else {
                    (Scaled::ZERO, Scaled::ZERO)
                };
                let fs = if has_opt("empty") { Scaled::ZERO } else { pt(30.0) };
                let tw = pw - m - m;
                let th = ph - m - m - hh - hs - fs;
                let osm = m - pt(72.27);
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw,
                    th,
                    cs: cur_cs,
                    osm,
                    esm: osm,
                    tm: osm,
                    hh,
                    hs,
                    fs,
                    pi: cur_pi,
                    bls: cur_bls,
                    ts: cur_ts,
                    ps: self.eqtb.skip(SkipReg::PARSKIP).width,
                    twocol: cur_twocol,
                    flush_bottom: cur_fb,
                    zero_origin: false,
                });
                mark_custom(self, false, false, false);
                true
            }
            "a4wide" => {
                let size = self.base_font_pt.round() as i32;
                let (tw, osm) = match size {
                    11 => (pt(442.65375), pt(9.03374)),
                    12 => (pt(460.72124), Scaled::ZERO),
                    _ => (pt(424.58624), pt(18.06749)),
                };
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw,
                    th: pt(646.0),
                    cs: cur_cs,
                    osm,
                    esm: osm,
                    tm: Scaled::ZERO,
                    hh: cur_hh,
                    hs: cur_hs,
                    fs: cur_fs,
                    pi: cur_pi,
                    bls: cur_bls,
                    ts: cur_ts,
                    ps: self.eqtb.skip(SkipReg::PARSKIP).width,
                    twocol: cur_twocol,
                    flush_bottom: cur_fb,
                    zero_origin: false,
                });
                mark_custom(self, false, false, false);
                true
            }
            "setspace" => {
                let (_, norm_bls) = self.nominal_normal_size_and_bls();
                self.install_setspace_macros(norm_bls, span);
                if has_opt("doublespacing") {
                    self.push_tex_snippet("\\doublespacing", span);
                } else if has_opt("onehalfspacing") {
                    self.push_tex_snippet("\\onehalfspacing", span);
                }
                true
            }
            "arxiv" => {
                let (w, h) = PaperKind::Letter.dimensions_pt();
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(469.75499),
                    th: pt(650.43),
                    cs: pt(10.0),
                    osm: Scaled::ZERO,
                    esm: Scaled::ZERO,
                    tm: pt(-39.0),
                    hh: pt(14.0),
                    hs: pt(25.0),
                    fs: pt(30.0),
                    pi: Scaled::ZERO,
                    bls: pt(10.95),
                    ts: pt(10.0),
                    ps: pt(5.5),
                    twocol: false,
                    flush_bottom: false,
                    zero_origin: false,
                });
                mark_custom(self, false, false, false);
                true
            }
            "jheppub" => {
                let (w, h) = PaperKind::A4.dimensions_pt();
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(430.20639),
                    th: pt(639.32349),
                    cs: pt(10.0),
                    osm: pt(83.65073),
                    esm: pt(83.65073),
                    tm: pt(42.25491),
                    hh: pt(16.90454),
                    hs: pt(25.35037),
                    fs: pt(59.15945),
                    pi: pt(20.39995),
                    bls: pt(14.96008),
                    ts: pt(11.0),
                    ps: Scaled::ZERO,
                    twocol: false,
                    flush_bottom: false,
                    zero_origin: true,
                });
                mark_custom(self, false, true, false);
                true
            }
            "jcappub" => {
                let (w, h) = PaperKind::A4.dimensions_pt();
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(440.0),
                    th: pt(642.0),
                    cs: pt(10.0),
                    osm: pt(13.0),
                    esm: pt(46.0),
                    tm: Scaled::ZERO,
                    hh: pt(13.0),
                    hs: Scaled::ZERO,
                    fs: pt(55.0),
                    pi: pt(24.47987),
                    bls: pt(13.6),
                    ts: pt(11.0),
                    ps: Scaled::ZERO,
                    twocol: false,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, false, false, false);
                true
            }
            "jmlr2e" | "jmlr" => {
                let (w, h) = PaperKind::Letter.dimensions_pt();
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(433.62),
                    th: pt(614.295),
                    cs: pt(10.0),
                    osm: pt(18.06749),
                    esm: pt(18.06749),
                    tm: pt(-36.135),
                    hh: pt(12.0),
                    hs: pt(43.06749),
                    fs: pt(30.0),
                    pi: pt(17.0),
                    bls: pt(13.6),
                    ts: pt(11.0),
                    ps: Scaled::ZERO,
                    twocol: false,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, false, false, false);
                true
            }
            "spconf" => {
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(506.45905),
                    th: pt(651.5681),
                    cs: pt(17.07164),
                    osm: pt(-17.64069),
                    esm: pt(-17.64069),
                    tm: Scaled::ZERO,
                    hh: Scaled::ZERO,
                    hs: Scaled::ZERO,
                    fs: pt(30.0),
                    pi: pt(15.0),
                    bls: pt(12.0),
                    ts: pt(10.0),
                    ps: Scaled::ZERO,
                    twocol: true,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, true, false, true);
                *switched_twocol = true;
                true
            }
            s if s == "aaai" || s.starts_with("aaai1") || s.starts_with("aaai2") => {
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(505.89),
                    th: pt(650.43),
                    cs: pt(27.10124),
                    osm: pt(-18.06749),
                    esm: pt(62.0),
                    tm: pt(-18.06749),
                    hh: Scaled::ZERO,
                    hs: Scaled::ZERO,
                    fs: pt(30.0),
                    pi: pt(10.0),
                    bls: pt(11.0),
                    ts: pt(10.0),
                    ps: Scaled::ZERO,
                    twocol: true,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, true, false, true);
                *switched_twocol = true;
                true
            }
            s if s.starts_with("ijcai") => {
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(505.89),
                    th: pt(650.43),
                    cs: pt(18.06749),
                    osm: pt(-18.06749),
                    esm: pt(-18.06749),
                    tm: pt(-18.06749),
                    hh: Scaled::ZERO,
                    hs: Scaled::ZERO,
                    fs: pt(30.0),
                    pi: pt(10.00002),
                    bls: pt(11.0),
                    ts: pt(10.0),
                    ps: Scaled::ZERO,
                    twocol: true,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, true, false, true);
                *switched_twocol = true;
                true
            }
            s if s.starts_with("coling") => {
                // COLING uses single-column A4 (`16cm x 24.7cm`).
                let (w, h) = PaperKind::A4.dimensions_pt();
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(455.24408),
                    th: pt(702.78297),
                    cs: pt(17.07182),
                    osm: Scaled::ZERO,
                    esm: pt(55.0),
                    tm: pt(-14.22636),
                    hh: pt(5.0),
                    hs: Scaled::ZERO,
                    fs: pt(30.0),
                    pi: pt(10.95003),
                    bls: pt(13.6),
                    ts: pt(11.0),
                    ps: Scaled::ZERO,
                    twocol: false,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, true, false, true);
                true
            }
            s if s.starts_with("acl")
                || s.starts_with("emnlp")
                || s.starts_with("naacl")
                || s.starts_with("eacl")
                || s.starts_with("conll") =>
            {
                // Pre-2017 NAACL/EMNLP with explicit `[letterpaper]` uses 6.5in x 9in on Letter;
                // standard ACL/EMNLP/EACL/CoNLL uses A4 (`16cm x 24.7cm`, `0.6cm` columnsep).
                let is_letter_naacl = (s.starts_with("naacl") || s == "emnlp2016" || s == "emnlp2015")
                    && self.eqtb.dimen(DimenReg::PDF_PAGE_WIDTH) > pt(605.0);
                if is_letter_naacl {
                    self.write_resolved_page_box(&ResolvedPageBox {
                        tw: pt(469.75499),
                        th: pt(650.43),
                        cs: pt(14.45377),
                        osm: Scaled::ZERO,
                        esm: pt(55.0),
                        tm: Scaled::ZERO,
                        hh: Scaled::ZERO,
                        hs: Scaled::ZERO,
                        fs: Scaled::ZERO,
                        pi: pt(10.95003),
                        bls: pt(13.6),
                        ts: pt(11.0),
                        ps: Scaled::ZERO,
                        twocol: true,
                        flush_bottom: true,
                        zero_origin: false,
                    });
                } else {
                    let (w, h) = PaperKind::A4.dimensions_pt();
                    self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                    self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                    let esm = if (s.starts_with("emnlp") && s >= "emnlp2020")
                        || (s.starts_with("acl") && s >= "acl2020")
                    {
                        pt(46.0)
                    } else {
                        pt(55.0)
                    };
                    self.write_resolved_page_box(&ResolvedPageBox {
                        tw: pt(455.24408),
                        th: pt(702.78297),
                        cs: pt(17.07182),
                        osm: Scaled::ZERO,
                        esm,
                        tm: pt(-14.22636),
                        hh: pt(5.0),
                        hs: Scaled::ZERO,
                        fs: pt(30.0),
                        pi: pt(10.95003),
                        bls: pt(13.6),
                        ts: pt(11.0),
                        ps: Scaled::ZERO,
                        twocol: true,
                        flush_bottom: true,
                        zero_origin: false,
                    });
                }
                mark_custom(self, true, false, true);
                *switched_twocol = true;
                true
            }
            s if s.starts_with("interspeech") => {
                let (w, h) = PaperKind::A4.dimensions_pt();
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                let bls = if s >= "interspeech2019" {
                    pt(10.44997)
                } else {
                    pt(12.0)
                };
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(483.69684),
                    th: pt(668.63976),
                    cs: pt(28.45274),
                    osm: pt(-14.45377),
                    esm: pt(-14.45377),
                    tm: Scaled::ZERO,
                    hh: Scaled::ZERO,
                    hs: pt(43.0),
                    fs: Scaled::ZERO,
                    pi: pt(15.0),
                    bls,
                    ts: pt(10.0),
                    ps: Scaled::ZERO,
                    twocol: true,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, true, false, true);
                *switched_twocol = true;
                true
            }
            s if s.starts_with("cvpr") || s.starts_with("iccv") || s.starts_with("wacv") => {
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(496.85625),
                    th: pt(641.39624),
                    cs: pt(22.58437),
                    osm: pt(-21.97014),
                    esm: pt(-21.97014),
                    tm: Scaled::ZERO,
                    hh: Scaled::ZERO,
                    hs: Scaled::ZERO,
                    fs: pt(30.0),
                    pi: pt(12.0),
                    bls: pt(12.0),
                    ts: pt(10.0),
                    ps: Scaled::ZERO,
                    twocol: true,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, true, false, true);
                *switched_twocol = true;
                true
            }
            s if s.starts_with("icml") => {
                let (w, h) = PaperKind::Letter.dimensions_pt();
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(487.8225),
                    th: pt(650.43),
                    cs: pt(18.06749),
                    osm: pt(-16.62178),
                    esm: pt(-16.62178),
                    tm: pt(-24.95781),
                    hh: pt(10.0),
                    hs: pt(10.0),
                    fs: Scaled::ZERO,
                    pi: Scaled::ZERO,
                    bls: pt(12.0),
                    ts: pt(10.0),
                    ps: pt(6.0),
                    twocol: true,
                    flush_bottom: true,
                    zero_origin: false,
                });
                mark_custom(self, true, false, true);
                *switched_twocol = true;
                true
            }
            s if s == "nips"
                || s.starts_with("nips_")
                || s.starts_with("corl")
                || s.starts_with("neurips") =>
            {
                let (w, h) = PaperKind::Letter.dimensions_pt();
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_WIDTH, pt(w), true);
                self.eqtb.set_dimen(DimenReg::PDF_PAGE_HEIGHT, pt(h), true);
                let bls = if has_opt("final")
                    || has_opt("preprint")
                    || s == "nips"
                    || s == "nips_2016"
                {
                    pt(10.95)
                } else {
                    pt(12.0)
                };
                self.write_resolved_page_box(&ResolvedPageBox {
                    tw: pt(397.48499),
                    th: pt(650.43),
                    cs: pt(10.0),
                    osm: pt(36.13501),
                    esm: pt(36.13501),
                    tm: pt(-37.0),
                    hh: pt(12.0),
                    hs: pt(25.0),
                    fs: pt(30.0),
                    pi: Scaled::ZERO,
                    bls,
                    ts: pt(10.0),
                    ps: pt(5.5),
                    twocol: false,
                    flush_bottom: false,
                    zero_origin: false,
                });
                mark_custom(self, true, false, false);
                true
            }
            _ => false,
        };
        if handled
            && !matches!(
                pkg_lower,
                "geometry" | "fullpage" | "a4wide" | "setspace"
            )
        {
            let pkg_fsize = self.eqtb.font().size_sp;
            let pkg_bls = self.eqtb.skip(SkipReg::BASELINESKIP).width;
            self.record_class_normal_metrics(pkg_fsize, pkg_bls, span);
            self.apply_nfss_size_and_bls(pkg_fsize, pkg_bls, true);
        }
        handled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_profile_lookup_assigns_unique_kind_ids_without_collision() {
        assert_eq!(lookup_class_profile("article", &[], None).cls_kind, 0);
        assert_eq!(lookup_class_profile("book", &[], None).cls_kind, 0);
        assert!(lookup_class_profile("book", &[], None).default_twoside);
        assert!(!is_supported_class_name("book"), "book must emit its unsupported-class warning");
        assert_eq!(lookup_class_profile("ieeetran", &[], None).cls_kind, 1);
        assert_eq!(lookup_class_profile("ieeeconf", &[], None).cls_kind, 1);
        assert_eq!(lookup_class_profile("revtex4-2", &[], None).cls_kind, 2);
        assert_eq!(
            lookup_class_profile("revtex4-2", &["preprint"], None).extra_flags,
            LAYOUT_FLAG_REVTEX_PREPRINT
        );
        assert_eq!(lookup_class_profile("acmart", &["sigconf"], None).cls_kind, 3);
        assert_eq!(lookup_class_profile("aa", &[], None).cls_kind, 4);
        assert_eq!(lookup_class_profile("amsart", &[], None).cls_kind, 5);
        assert_eq!(lookup_class_profile("amsproc", &[], None).cls_kind, 5);
        assert_eq!(lookup_class_profile("llncs", &[], None).cls_kind, 6);
        assert_eq!(lookup_class_profile("svjour3", &[], None).cls_kind, 6);
        assert_eq!(lookup_class_profile("elsarticle", &["3p"], None).cls_kind, 7);
        assert_eq!(lookup_class_profile("elsarticle", &["5p"], None).cls_kind, 8);
        assert_eq!(lookup_class_profile("elsarticle", &["1p"], None).cls_kind, 9);
        assert_eq!(lookup_class_profile("mnras", &[], None).cls_kind, 10);
        assert_eq!(lookup_class_profile("svjour3", &["twocolumn"], None).cls_kind, 11);
        assert_eq!(lookup_class_profile("iopart", &[], Some(12)).cls_kind, 12);
        assert_eq!(lookup_class_profile("aastex63", &[], None).cls_kind, 13);
        assert_eq!(lookup_class_profile("aastex631", &[], None).cls_kind, 13);
    }

    #[test]
    fn split_top_level_commas_preserves_braced_pairs() {
        let parts = split_top_level_commas("a4paper, hmargin={1in, 2in}, total={6.5in,9in}");
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[1].trim(), "hmargin={1in, 2in}");
        assert_eq!(parts[2].trim(), "total={6.5in,9in}");
    }
}
