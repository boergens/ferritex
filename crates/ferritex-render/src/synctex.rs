use std::fmt::Write as _;

use ferritex_core::{Scaled, SourceSpan};
use ferritex_layout::{LayoutElement, ShippedPage};

/// Forward SyncTeX result mapping a 1-based source line to a page bounding box (in PDF/SVG `bp`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncTexRect {
    pub page_index: usize,
    pub page_number: usize,
    pub line: u32,
    pub x_bp: f64,
    pub y_bp: f64,
    pub width_bp: f64,
    pub height_bp: f64,
}

impl SyncTexRect {
    pub fn to_json(&self) -> String {
        format!(
            r#"{{"found":true,"page_index":{},"page_number":{},"line":{},"x_bp":{:.2},"y_bp":{:.2},"width_bp":{:.2},"height_bp":{:.2}}}"#,
            self.page_index,
            self.page_number,
            self.line,
            self.x_bp,
            self.y_bp,
            self.width_bp,
            self.height_bp
        )
    }
}

/// Inverse SyncTeX result mapping a `(page_index, x_bp, y_bp)` viewport click back to a source span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncTexLocation {
    pub file_id: u16,
    pub line: u32,
    pub start_offset: u32,
    pub end_offset: u32,
    pub page_index: usize,
    pub x_bp: f64,
    pub y_bp: f64,
    pub width_bp: f64,
    pub height_bp: f64,
    pub distance_bp: f64,
}

impl SyncTexLocation {
    pub fn to_json(&self) -> String {
        format!(
            r#"{{"found":true,"file_id":{},"line":{},"start_offset":{},"end_offset":{},"page_index":{},"x_bp":{:.2},"y_bp":{:.2},"width_bp":{:.2},"height_bp":{:.2},"distance_bp":{:.2}}}"#,
            self.file_id,
            self.line,
            self.start_offset,
            self.end_offset,
            self.page_index,
            self.x_bp,
            self.y_bp,
            self.width_bp,
            self.height_bp,
            self.distance_bp
        )
    }
}

#[derive(Clone, Copy)]
struct ElementBox {
    span: SourceSpan,
    x_bp: f64,
    y_bp: f64,
    w_bp: f64,
    h_bp: f64,
    is_glyph: bool,
}

fn element_bbox(el: &LayoutElement) -> Option<ElementBox> {
    match el {
        LayoutElement::GlyphRun {
            x,
            baseline_y,
            font,
            width,
            span,
            ..
        } => {
            if span.line == 0 {
                return None;
            }
            let size_bp = font.size_sp.to_bp_f64().max(6.0);
            let x_bp = x.to_bp_f64();
            let y_bp = (baseline_y.to_bp_f64() - 0.80 * size_bp).max(0.0);
            let w_bp = width.to_bp_f64().max(size_bp * 0.35);
            let h_bp = size_bp * 1.15;
            Some(ElementBox {
                span: *span,
                x_bp,
                y_bp,
                w_bp,
                h_bp,
                is_glyph: true,
            })
        }
        LayoutElement::Rule {
            x,
            top_y,
            width,
            height,
            span,
            ..
        }
        | LayoutElement::Image {
            x,
            top_y,
            width,
            height,
            span,
            ..
        }
        | LayoutElement::VectorGraphic {
            x,
            top_y,
            width,
            height,
            span,
            ..
        }
        | LayoutElement::LinkAnnotation {
            x,
            top_y,
            width,
            height,
            span,
            ..
        } => {
            if span.line == 0 {
                return None;
            }
            Some(ElementBox {
                span: *span,
                x_bp: x.to_bp_f64(),
                y_bp: top_y.to_bp_f64(),
                w_bp: width.to_bp_f64().max(1.0),
                h_bp: height.to_bp_f64().max(1.0),
                is_glyph: false,
            })
        }
        LayoutElement::Destination { .. } => None,
    }
}

/// Forward SyncTeX lookup: given a 1-based source `line`, locate the matching visual
/// bounding box on `pages` (falling back to the closest typeset line if `line` is blank/macro).
pub fn synctex_forward(pages: &[ShippedPage], target_line: u32) -> Option<SyncTexRect> {
    if pages.is_empty() || target_line == 0 {
        return None;
    }

    // 1. Try exact line match first; otherwise find the nearest typeset line (preferring >= target_line).
    let mut best_line: Option<(u32, usize, u32)> = None; // (score, page_idx, matched_line)
    for (page_idx, page) in pages.iter().enumerate() {
        for el in &page.elements {
            let Some(eb) = element_bbox(el) else {
                continue;
            };
            if eb.span.line == target_line {
                best_line = Some((0, page_idx, target_line));
                break;
            }
            let diff = eb.span.line.abs_diff(target_line);
            // Strongly prefer the upcoming typeset element (`>= target_line`) within 8 lines
            // so clicking `\begin{equation}` or inter-paragraph whitespace highlights the block below.
            let score = if eb.span.line >= target_line {
                diff
            } else {
                diff + 8
            };
            if best_line.map_or(true, |(best_s, _, _)| score < best_s) {
                best_line = Some((score, page_idx, eb.span.line));
            }
        }
        if matches!(best_line, Some((0, _, _))) {
            break;
        }
    }

    let (_, page_index, matched_line) = best_line?;
    let page = pages.get(page_index)?;

    let mut anchor: Option<ElementBox> = None;
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for el in &page.elements {
        let Some(eb) = element_bbox(el) else {
            continue;
        };
        if eb.span.line != matched_line {
            continue;
        }
        if let Some(first) = anchor {
            // Merge elements belonging to the same visual band/column without spanning two columns
            if (eb.y_bp - first.y_bp).abs() > 42.0 || (eb.x_bp - first.x_bp).abs() > 260.0 {
                continue;
            }
        } else {
            anchor = Some(eb);
        }
        min_x = min_x.min(eb.x_bp);
        min_y = min_y.min(eb.y_bp);
        max_x = max_x.max(eb.x_bp + eb.w_bp);
        max_y = max_y.max(eb.y_bp + eb.h_bp);
    }

    if !min_x.is_finite() {
        return None;
    }

    Some(SyncTexRect {
        page_index,
        page_number: page.page_number,
        line: matched_line,
        x_bp: min_x,
        y_bp: min_y,
        width_bp: (max_x - min_x).max(4.0),
        height_bp: (max_y - min_y).max(8.0),
    })
}

pub fn synctex_forward_json(pages: &[ShippedPage], line: u32) -> String {
    match synctex_forward(pages, line) {
        Some(rect) => rect.to_json(),
        None => String::from(r#"{"found":false}"#),
    }
}

/// Inverse SyncTeX lookup: map a `(page_index, x_bp, y_bp)` viewport coordinate to the closest
/// `SourceSpan` on that page.
pub fn synctex_inverse(
    pages: &[ShippedPage],
    page_index: usize,
    x_bp: f64,
    y_bp: f64,
) -> Option<SyncTexLocation> {
    let page = pages.get(page_index)?;
    let mut best: Option<(f64, bool, f64, ElementBox)> = None; // (weighted_dist_sq, !is_glyph, area, box)

    for el in &page.elements {
        let Some(eb) = element_bbox(el) else {
            continue;
        };
        let dx = if x_bp < eb.x_bp {
            eb.x_bp - x_bp
        } else if x_bp > eb.x_bp + eb.w_bp {
            x_bp - (eb.x_bp + eb.w_bp)
        } else {
            0.0
        };
        let dy = if y_bp < eb.y_bp {
            eb.y_bp - y_bp
        } else if y_bp > eb.y_bp + eb.h_bp {
            y_bp - (eb.y_bp + eb.h_bp)
        } else {
            0.0
        };
        // Weight vertical proximity more strongly than horizontal margin distance
        let weighted_sq = dx * dx + (dy * 2.5) * (dy * 2.5);
        let area = eb.w_bp * eb.h_bp;
        let cand_key = (weighted_sq, !eb.is_glyph, area);

        let replace = match best {
            None => true,
            Some((b_dist, b_not_glyph, b_area, _)) => {
                if (cand_key.0 - b_dist).abs() > 1e-6 {
                    cand_key.0 < b_dist
                } else if cand_key.1 != b_not_glyph {
                    !cand_key.1
                } else {
                    cand_key.2 < b_area
                }
            }
        };
        if replace {
            best = Some((weighted_sq, !eb.is_glyph, area, eb));
        }
    }

    let (_, _, _, winner) = best?;
    let raw_dx = if x_bp < winner.x_bp {
        winner.x_bp - x_bp
    } else if x_bp > winner.x_bp + winner.w_bp {
        x_bp - (winner.x_bp + winner.w_bp)
    } else {
        0.0
    };
    let raw_dy = if y_bp < winner.y_bp {
        winner.y_bp - y_bp
    } else if y_bp > winner.y_bp + winner.h_bp {
        y_bp - (winner.y_bp + winner.h_bp)
    } else {
        0.0
    };
    let distance_bp = (raw_dx * raw_dx + raw_dy * raw_dy).sqrt();

    Some(SyncTexLocation {
        file_id: winner.span.file.0,
        line: winner.span.line,
        start_offset: winner.span.start,
        end_offset: winner.span.end,
        page_index,
        x_bp: winner.x_bp,
        y_bp: winner.y_bp,
        width_bp: winner.w_bp,
        height_bp: winner.h_bp,
        distance_bp,
    })
}

pub fn synctex_inverse_json(
    pages: &[ShippedPage],
    page_index: usize,
    x_bp: f64,
    y_bp: f64,
) -> String {
    match synctex_inverse(pages, page_index, x_bp, y_bp) {
        Some(loc) => loc.to_json(),
        None => String::from(r#"{"found":false}"#),
    }
}

/// Emit a standard Jerome Laurens `SyncTeX Version:1` `.synctex` file for external PDF viewers
/// (Zathura, Skim, SumatraPDF, Evince, VS Code LaTeX Workshop).
pub fn write_synctex(input_filename: &str, pages: &[ShippedPage]) -> Vec<u8> {
    write_synctex_files(&[input_filename.to_string()], pages)
}

#[inline]
fn decimal_digits_usize(mut v: usize) -> usize {
    let mut d = 1usize;
    while v >= 10 {
        v /= 10;
        d += 1;
    }
    d
}

/// Format a single `ShippedPage`'s SyncTeX chunk (`!{prev_tail_len}\n` .. `}{page_number}\n`)
/// and return `(chunk_string, page_record_count)`. Because SyncTeX `!` byte offsets are
/// strictly local between consecutive marks, every page's chunk depends only on `page` and
/// the previous page's `page_number`!
fn format_synctex_page_chunk(
    page: &ShippedPage,
    prev_tail_len: usize,
    files_len: usize,
) -> (String, usize) {
    let tag_of = |span: &SourceSpan| -> usize {
        let i = span.file.0 as usize;
        if i < files_len { i + 1 } else { 1 }
    };
    let mut out = String::with_capacity(page.elements.len() * 40 + 128);
    let _ = writeln!(out, "!{prev_tail_len}");
    let body_mark = out.len();

    let pw = page.page_width.0;
    let ph = page.page_height.0;
    let _ = writeln!(out, "{{{}", page.page_number);
    let _ = writeln!(out, "[1,1:0,{ph}:{pw},{ph},0");
    let mut record_count = 1usize;

    // Group adjacent glyph/box elements sharing `(line, y_sp)` into clean hbox records
    let mut idx = 0usize;
    while idx < page.elements.len() {
        match &page.elements[idx] {
            LayoutElement::GlyphRun {
                x,
                baseline_y,
                font,
                width,
                span,
                ..
            } if span.line > 0 => {
                let line = span.line;
                let base_sp = baseline_y.0;
                let mut min_x = x.0;
                let mut max_x = x.0.saturating_add(width.0);
                let mut max_h = (font.size_sp.0 as i64 * 4 / 5) as i32;
                let mut max_d = (font.size_sp.0 as i64 / 5) as i32;

                let mut next = idx + 1;
                while next < page.elements.len() {
                    if let LayoutElement::GlyphRun {
                        x: nx,
                        baseline_y: nby,
                        font: nf,
                        width: nw,
                        span: nspan,
                        ..
                    } = &page.elements[next]
                    {
                        if nspan.line == line
                            && nspan.file == span.file
                            && (nby.0 - base_sp).abs() <= Scaled::ONE_PT.0
                        {
                            min_x = min_x.min(nx.0);
                            max_x = max_x.max(nx.0.saturating_add(nw.0));
                            max_h = max_h.max((nf.size_sp.0 as i64 * 4 / 5) as i32);
                            max_d = max_d.max((nf.size_sp.0 as i64 / 5) as i32);
                            next += 1;
                            continue;
                        }
                    }
                    break;
                }

                let w_sp = (max_x - min_x).max(Scaled::ONE_PT.0);
                let tag = tag_of(span);
                let _ = writeln!(out, "({tag},{line}:{min_x},{base_sp}:{w_sp},{max_h},{max_d}");
                let _ = writeln!(out, "x{tag},{line}:{max_x},{base_sp}");
                let _ = writeln!(out, ")");
                record_count += 2;
                idx = next;
            }
            LayoutElement::Rule {
                x,
                top_y,
                width,
                height,
                span,
                ..
            }
            | LayoutElement::Image {
                x,
                top_y,
                width,
                height,
                span,
                ..
            }
            | LayoutElement::VectorGraphic {
                x,
                top_y,
                width,
                height,
                span,
                ..
            } if span.line > 0 => {
                // A rule record (SyncTeX `r<tag>,<line>:<x>,<y>:<W>,<H>,<D>`) for rules,
                // images and drawings: their box on the page, baseline at the bottom.
                let bot_sp = top_y.0.saturating_add(height.0);
                let _ = writeln!(
                    out,
                    "r{},{}:{},{}:{},{},0",
                    tag_of(span),
                    span.line,
                    x.0,
                    bot_sp,
                    width.0.max(Scaled::ONE_PT.0),
                    height.0.max(Scaled::ONE_PT.0)
                );
                record_count += 1;
                idx += 1;
            }
            _ => {
                idx += 1;
            }
        }
    }

    let _ = writeln!(out, "]");
    let page_delta = out.len() - body_mark;
    let _ = writeln!(out, "!{page_delta}");
    let _ = writeln!(out, "}}{}", page.page_number);
    (out, record_count)
}

/// SyncTeX for a document made of several files: `files[0]` is the main file and
/// `files[i]` the file with `FileId(i)`; each gets an `Input:` line with tag `i + 1`.
pub fn write_synctex_files(files: &[String], pages: &[ShippedPage]) -> Vec<u8> {
    #[cfg(not(target_arch = "wasm32"))]
    let parallel = pages.len() >= 8;
    #[cfg(target_arch = "wasm32")]
    let parallel = false;
    write_synctex_files_mode(files, pages, parallel)
}

fn write_synctex_files_mode(files: &[String], pages: &[ShippedPage], parallel: bool) -> Vec<u8> {
    let mut header = String::with_capacity(256 + files.len() * 64);
    let _ = writeln!(header, "SyncTeX Version:1");
    for (i, f) in files.iter().enumerate() {
        let _ = writeln!(header, "Input:{}:{f}", i + 1);
    }
    let _ = writeln!(header, "Output:pdf");
    let _ = writeln!(header, "Magnification:1000");
    let _ = writeln!(header, "Unit:1");
    let _ = writeln!(header, "X Offset:0");
    let _ = writeln!(header, "Y Offset:0");
    let _ = writeln!(header, "Content:");

    let files_len = files.len();

    #[cfg(not(target_arch = "wasm32"))]
    let page_chunks: Vec<(String, usize)> = if parallel && pages.len() >= 8 {
        let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
        let workers = pages.len().div_ceil(4).min(avail).min(16);
        if workers > 1 {
            let chunk_size = pages.len().div_ceil(workers);
            std::thread::scope(|sc| {
                let mut handles = Vec::with_capacity(workers);
                for (c_idx, chunk) in pages.chunks(chunk_size).enumerate() {
                    let base_i = c_idx * chunk_size;
                    handles.push(sc.spawn(move || {
                        let mut v = Vec::with_capacity(chunk.len());
                        for (off, page) in chunk.iter().enumerate() {
                            let global_i = base_i + off;
                            let prev_tail = if global_i == 0 {
                                0
                            } else {
                                2 + decimal_digits_usize(pages[global_i - 1].page_number)
                            };
                            v.push(format_synctex_page_chunk(page, prev_tail, files_len));
                        }
                        v
                    }));
                }
                handles
                    .into_iter()
                    .flat_map(|h| h.join().expect("synctex format worker"))
                    .collect()
            })
        } else {
            pages
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let prev = if i == 0 {
                        0
                    } else {
                        2 + decimal_digits_usize(pages[i - 1].page_number)
                    };
                    format_synctex_page_chunk(p, prev, files_len)
                })
                .collect()
        }
    } else {
        pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let prev = if i == 0 {
                    0
                } else {
                    2 + decimal_digits_usize(pages[i - 1].page_number)
                };
                format_synctex_page_chunk(p, prev, files_len)
            })
            .collect()
    };

    #[cfg(target_arch = "wasm32")]
    let page_chunks: Vec<(String, usize)> = {
        let _ = parallel;
        pages
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let prev = if i == 0 {
                    0
                } else {
                    2 + decimal_digits_usize(pages[i - 1].page_number)
                };
                format_synctex_page_chunk(p, prev, files_len)
            })
            .collect()
    };

    let record_count: usize = page_chunks.iter().map(|(_, r)| *r).sum();
    let post_delta = pages
        .last()
        .map_or(0, |p| 2 + decimal_digits_usize(p.page_number));

    let mut postamble = String::with_capacity(96);
    let _ = writeln!(postamble, "Postamble:");
    let _ = writeln!(postamble, "Count:{record_count}");
    let _ = writeln!(postamble, "!{post_delta}");
    let _ = writeln!(postamble, "Post Scriptum:");

    let body_bytes: usize = page_chunks.iter().map(|(s, _)| s.len()).sum();
    let mut out = Vec::with_capacity(header.len() + body_bytes + postamble.len());
    out.extend_from_slice(header.as_bytes());
    for (s, _) in &page_chunks {
        out.extend_from_slice(s.as_bytes());
    }
    out.extend_from_slice(postamble.as_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_core::{FileId, FontKey, FontStyle};

    fn sample_page() -> ShippedPage {
        let font = FontKey {
            style: FontStyle::Roman,
            size_sp: Scaled::from_pt_f64(10.0),
            tfm_id: 0,
            expand_permille: 0,
        };
        ShippedPage {
            page_number: 1,
            display_number: 1,
            page_width: Scaled::from_pt_f64(612.0),
            page_height: Scaled::from_pt_f64(792.0),
            page_bg_rgba: None,
            elements: vec![
                LayoutElement::GlyphRun {
                    x: Scaled::from_pt_f64(72.0),
                    baseline_y: Scaled::from_pt_f64(120.0),
                    text: String::from("1 Introduction"),
                    font,
                    width: Scaled::from_pt_f64(90.0),
                    color_rgba: 0x0000_00ff,
                    span: SourceSpan::new(FileId::MAIN, 10, 32, 5),
                },
                LayoutElement::GlyphRun {
                    x: Scaled::from_pt_f64(72.0),
                    baseline_y: Scaled::from_pt_f64(150.0),
                    text: String::from("We prove spectral convergence."),
                    font,
                    width: Scaled::from_pt_f64(165.0),
                    color_rgba: 0x0000_00ff,
                    span: SourceSpan::new(FileId::MAIN, 40, 82, 8),
                },
            ],
            outlines: Vec::new(),
            content_hash: 42,
        }
    }

    #[test]
    fn synctex_forward_and_inverse_roundtrip() {
        let pages = vec![sample_page()];

        // Exact forward lookup on line 8
        let rect = synctex_forward(&pages, 8).expect("forward line 8");
        assert_eq!(rect.page_index, 0);
        assert_eq!(rect.line, 8);
        assert!(rect.x_bp > 70.0 && rect.x_bp < 74.0);

        // Blank line 6 falls back forward to line 8
        let fallback = synctex_forward(&pages, 6).expect("forward blank line 6");
        assert_eq!(fallback.line, 8);

        // Inverse click near (110bp, 147bp) maps back to line 8
        let inv = synctex_inverse(&pages, 0, 110.0, 147.0).expect("inverse click");
        assert_eq!(inv.line, 8);
        assert_eq!(inv.start_offset, 40);
        assert!(inv.distance_bp < 1.0);

        // Verify `.synctex` file structure
        let bytes = write_synctex("paper.tex", &pages);
        let text = String::from_utf8(bytes).expect("utf8 synctex");
        assert!(text.starts_with("SyncTeX Version:1\nInput:1:paper.tex\n"));
        assert!(text.contains("{1\n"));
        assert!(text.contains("(1,8:"));
        assert!(text.ends_with("Post Scriptum:\n"));
    }

    #[test]
    fn parallel_synctex_matches_serial_byte_for_byte_across_many_pages() {
        let pages: Vec<ShippedPage> = (1..=25)
            .map(|p| {
                let mut pg = sample_page();
                pg.page_number = if p >= 10 { p * 5 } else { p }; // test 1-, 2-, and 3-digit page numbers
                pg.display_number = pg.page_number as i32;
                pg
            })
            .collect();
        let files = vec!["main.tex".to_string(), "sec1.tex".to_string()];
        let par = write_synctex_files_mode(&files, &pages, true);
        let ser = write_synctex_files_mode(&files, &pages, false);
        assert_eq!(par, ser);
    }
}
