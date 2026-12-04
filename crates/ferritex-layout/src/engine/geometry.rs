//! Class font activation and `\begin{document}` page-geometry synchronization.
//!
//! All `\documentclass`, `\usepackage`, and `\geometry` options are executed by the TeX VM
//! (`ferritex_vm::vm::latex::classes`). This module performs only `\begin{document}` font
//! binding and `latex.ltx`'s `\columnwidth`/`\hsize` + margin offset synchronization.

use super::*;

/// Bind class-specific TeX Live virtual fonts at `\begin{document}` (before checkpoint 0 is
/// captured): for `acmart` (`cls_kind == 3`), load `omlnxlmi.fd` (`nxlmi03`/`037`/`035` ->
/// `LibertineMathMI`) into `\fam1` and `LinLibertineT-tlf-ot1` when TeX Live provides them;
/// for conference packages/classes that load Times, activate `ptmr7t` virtual fonts.
pub(in crate::engine) fn activate_class_fonts(
    eqtb: &mut Eqtb,
    fonts: &mut FontSystem,
    vfs: &dyn VirtualFileSystem,
) {
    let flags = eqtb.count(LAYOUT_CLASS_REG);
    let cls_kind = flags & 0xFF;
    if (flags & LAYOUT_FLAG_TIMES_FONT) != 0 {
        fonts.activate_times_virtual_fonts(vfs);
    }
    if eqtb.count(SECTION_STYLE_REG) != 0 && vfs.read_tfm("cmssbx10").is_some() {
        let _ = fonts.shared_font("cmssbx10", Scaled::from_pt_int(10), vfs);
    }
    if cls_kind == 3 {
        if (flags & LAYOUT_FLAG_SIG_ALTERNATE) != 0 {
            for cand in ["phvb7t", "cmssbx10", "phvr7t", "cmss10", "ptmb7t", "cmbx12"] {
                if vfs.read_tfm(cand).is_some() {
                    let _ = fonts.shared_font(cand, Scaled::from_pt_int(10), vfs);
                }
            }
        } else {
            fonts.activate_libertine_virtual_fonts(vfs);
            if eqtb.math_fam_font(0, 1) == 0 && vfs.read_tfm("nxlmi03").is_some() {
                let tiers = [
                    (0usize, "nxlmi03", Scaled::from_pt_int(10)),
                    (1usize, "nxlmi037", Scaled::from_pt_f64(7.3)),
                    (2usize, "nxlmi035", Scaled::from_pt_f64(5.5)),
                ];
                for (tier, tfm_name, sz) in tiers {
                    let fk = fonts.shared_font(tfm_name, sz, vfs);
                    fonts.set_skewchar(fk.tfm_id, 127);
                    eqtb.set_math_fam_font(tier, 1, fk.tfm_id, true);
                }
            }
            for cand in [
                "LinLibertineT-tlf-ot1",
                "LinBiolinumTB-tlf-ot1",
                "LinBiolinumT-tlf-ot1",
                "LinBiolinumTI-tlf-ot1",
                "cmssbx10",
                "cmss10",
            ] {
                if vfs.read_tfm(cand).is_some() {
                    let _ = fonts.shared_font(cand, Scaled::from_pt_int(10), vfs);
                }
            }
        }
    }
}

/// Perform `latex.ltx`'s `\begin{document}` synchronization: derive `\columnwidth` and `\hsize`
/// from `\textwidth` (so preamble `\setlength{\textwidth}{...}` / `\addtolength` take effect)
/// and sync physical page offsets (`HOFFSET`, `VOFFSET`) from `\oddsidemargin` / `\topmargin`.
pub(in crate::engine) fn apply_begin_document_geometry(eqtb: &mut Eqtb) {
    let cls_flags = eqtb.count(LAYOUT_CLASS_REG);
    let cols = eqtb.count(CountReg::COLUMN_COUNT);
    let cur_full_tw = eqtb.dimen(DimenReg::FULL_TEXTWIDTH);

    if cur_full_tw.sp() > 0 {
        let cs = eqtb.dimen(DimenReg::COLUMN_SEP);
        let target_hsize = if cols >= 2 {
            Scaled::from_sp(((cur_full_tw - cs).sp()).max(1) / 2)
        } else {
            cur_full_tw
        };
        let prev_hsize = eqtb.dimen(DimenReg::HSIZE);
        eqtb.set_dimen(DimenReg::HSIZE, target_hsize, true);
        eqtb.set_dimen(DimenReg::COLUMNWIDTH, target_hsize, true);
        if (target_hsize - prev_hsize).sp().abs() > 4 {
            eqtb.set_dimen(DimenReg::LATEX_LINEWIDTH, target_hsize, true);
        }
    }

    if (cls_flags & LAYOUT_FLAG_LATEX_DOC) != 0 {
        let origin = if (cls_flags & LAYOUT_FLAG_ZERO_ORIGIN) != 0 {
            Scaled::ZERO
        } else {
            Scaled::from_pt_f64(72.27)
        };
        let odd_m = eqtb.dimen(DimenReg::LATEX_ODDSIDEMARGIN);
        eqtb.set_dimen(
            DimenReg::HOFFSET,
            (origin + odd_m).max(Scaled::from_pt_int(8)),
            true,
        );
        let top_m = eqtb.dimen(DimenReg::LATEX_TOPMARGIN);
        let hh = eqtb.dimen(DimenReg::LATEX_HEADHEIGHT);
        let hs = eqtb.dimen(DimenReg::LATEX_HEADSEP);
        eqtb.set_dimen(
            DimenReg::VOFFSET,
            (origin + top_m + hh + hs).max(Scaled::from_pt_int(8)),
            true,
        );
    }
}
