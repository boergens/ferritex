//! LaTeX's font-size commands for the standard classes, from size10.clo, size11.clo and
//! size12.clo in TeX Live (`\@setfontsize\large\@xiipt{14}` and so on).

/// `\tiny` … `\Huge`, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LatexSize {
    Tiny,
    Script,
    Footnote,
    Small,
    Normal,
    Large,
    Large2,
    Large3,
    Huge,
    Huge2,
}

/// `(font size, \baselineskip)` in pt for `size` in a document of class option `class_pt`
/// (10, 11 or 12; other values scale the 10pt table).
pub fn latex_size_pt(class_pt: i32, size: LatexSize) -> (f64, f64) {
    use LatexSize::*;
    // size10.clo
    const S10: [(f64, f64); 10] = [
        (5.0, 6.0),
        (7.0, 8.0),
        (8.0, 9.5),
        (9.0, 11.0),
        (10.0, 12.0),
        (12.0, 14.0),
        (14.4, 18.0),
        (17.28, 22.0),
        (20.74, 25.0),
        (24.88, 30.0),
    ];
    // size11.clo
    const S11: [(f64, f64); 10] = [
        (6.0, 7.0),
        (8.0, 9.5),
        (9.0, 11.0),
        (10.0, 12.0),
        (10.95, 13.6),
        (12.0, 14.0),
        (14.4, 18.0),
        (17.28, 22.0),
        (20.74, 25.0),
        (24.88, 30.0),
    ];
    // size12.clo (\let\Huge=\huge)
    const S12: [(f64, f64); 10] = [
        (6.0, 7.0),
        (8.0, 9.5),
        (10.0, 12.0),
        (10.95, 13.6),
        (12.0, 14.5),
        (14.4, 18.0),
        (17.28, 22.0),
        (20.74, 25.0),
        (24.88, 30.0),
        (24.88, 30.0),
    ];
    let i = match size {
        Tiny => 0,
        Script => 1,
        Footnote => 2,
        Small => 3,
        Normal => 4,
        Large => 5,
        Large2 => 6,
        Large3 => 7,
        Huge => 8,
        Huge2 => 9,
    };
    match class_pt {
        11 => S11[i],
        12 => S12[i],
        10 | 0 => S10[i],
        other => {
            let f = other as f64 / 10.0;
            (S10[i].0 * f, S10[i].1 * f)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_sizes_match_the_clo_files() {
        assert_eq!(latex_size_pt(10, LatexSize::Normal), (10.0, 12.0));
        assert_eq!(latex_size_pt(11, LatexSize::Normal), (10.95, 13.6));
        assert_eq!(latex_size_pt(12, LatexSize::Normal), (12.0, 14.5));
        assert_eq!(latex_size_pt(12, LatexSize::Large2), (17.28, 22.0));
        assert_eq!(latex_size_pt(9, LatexSize::Normal), (9.0, 10.8));
    }
}
