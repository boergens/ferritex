mod glyph_unicode;
mod glyphs;
mod pdffonts;
mod type1;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use ferritex_core::{
    decode_png_for_pdf, extract_pdf_page_form, inspect_graphic_bytes, ArrowKind, DashStyle,
    DecodedPngData, ExtractedPdfForm, GraphicFormat, GraphicMetadata, LinkTarget, OutlineEntry,
    Scaled, VectorOp,
};
use ferritex_fonts::FontSystem;
use ferritex_layout::{LayoutElement, ShippedPage};
use ferritex_vfs::VirtualFileSystem;

/// Zero-asset convenience wrapper (uses Standard 14 Type1 fonts when VFS `.pfb` outlines aren't passed).
pub fn write_pdf(pages: &[ShippedPage]) -> Vec<u8> {
    write_pdf_with_fonts(pages, None, None)
}


/// Writes a spec-compliant PDF 1.7 document, embedding genuine Type1 `.pfb` Computer Modern,
/// Virtual Font (`ptmr7t.vf` -> `utmr8a.pfb`), and `StandardSymL` (`usyr.pfb`) vector font outlines
/// (`/FontFile` + `/FontDescriptor` + exact TFM `/Widths`) whenever `vfs` provides `.pfb` binaries!
/// Write a PDF and also return warnings (characters no available font could draw).
pub fn write_pdf_report(
    pages: &[ShippedPage],
    fonts: Option<&FontSystem>,
    vfs: Option<&dyn VirtualFileSystem>,
) -> (Vec<u8>, Vec<String>) {
    let mut pf = pdffonts::PdfFonts::new(fonts, vfs);
    let pdf = write_pdf_inner(pages, &mut pf, vfs);
    let warnings = pf
        .missing
        .iter()
        .map(|(tfm, ch)| format!("no glyph for '{ch}' (U+{:04X}) in font {tfm} or the fallback fonts", *ch as u32))
        .collect();
    (pdf, warnings)
}

pub fn write_pdf_with_fonts(
    pages: &[ShippedPage],
    fonts: Option<&FontSystem>,
    vfs: Option<&dyn VirtualFileSystem>,
) -> Vec<u8> {
    write_pdf_report(pages, fonts, vfs).0
}

fn write_pdf_inner(
    pages: &[ShippedPage],
    pf: &mut pdffonts::PdfFonts,
    vfs: Option<&dyn VirtualFileSystem>,
) -> Vec<u8> {
    let mut pdf: Vec<u8> = Vec::with_capacity(pages.len() * 4096 + 65_536);
    pdf.extend_from_slice(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n");

    // Dynamic PDF object allocator (`1` = Catalog, `2` = Pages)
    let mut offsets: Vec<usize> = vec![0, 0, 0];
    let alloc_obj = |offsets: &mut Vec<usize>| -> usize {
        let id = offsets.len();
        offsets.push(0);
        id
    };
    let font_res_entries = String::new();

    // Pre-scan all pages for:
    //  1) Unique external graphics (`PNG`, `JPEG`, and `.pdf` Form XObjects)
    //  2) Named destinations (`\label`, `\section`, `\bibitem`, `\pdfdest`)
    //  3) Hierarchical PDF Bookmarks (`/Outlines`)
    let mut xobj_map: HashMap<String, EmbeddedXObjectInfo> = HashMap::new();
    let mut xobj_res_entries = String::new();
    let mut next_xobj_num = 1u32;

    if let Some(v) = vfs {
        let mut seen_assets: HashSet<&str> = HashSet::new();
        let mut todo_assets: Vec<(String, Arc<[u8]>)> = Vec::new();
        for page in pages {
            for el in &page.elements {
                if let LayoutElement::Image { asset_path, .. } = el {
                    if seen_assets.insert(asset_path.as_str()) {
                        if let Some(bytes) = v.read_file(asset_path) {
                            todo_assets.push((asset_path.clone(), bytes));
                        }
                    }
                }
            }
        }
        let prepared = prepare_xobject_assets(&todo_assets);
        for ((asset_path, bytes), prep_opt) in todo_assets.into_iter().zip(prepared) {
            let Some(prep) = prep_opt else { continue };
            let info = write_prepared_xobject(
                prep,
                &bytes,
                next_xobj_num,
                &font_res_entries,
                &mut pdf,
                &mut offsets,
            );
            let _ = write!(xobj_res_entries, "/{} {} 0 R ", info.alias, info.obj_id);
            xobj_map.insert(asset_path, info);
            next_xobj_num += 1;
        }
    }

    // Pre-allocate Page + Stream object IDs so internal `/Link` annotations & `/Outlines`
    // can reference exact destination page object IDs in a single pass!
    let mut page_obj_ids = Vec::with_capacity(pages.len());
    let mut stream_obj_ids = Vec::with_capacity(pages.len());
    for _ in pages {
        page_obj_ids.push(alloc_obj(&mut offsets));
        stream_obj_ids.push(alloc_obj(&mut offsets));
    }

    let mut dest_coords: HashMap<String, (usize, f64, f64)> = HashMap::new();
    let mut all_outlines: Vec<OutlineEntry> = Vec::new();
    for (p_idx, page) in pages.iter().enumerate() {
        let h_bp = page.page_height.to_bp_f64();
        for el in &page.elements {
            if let LayoutElement::Destination { name, x, top_y } = el {
                let dx = x.to_bp_f64().max(0.0);
                let dy = (h_bp - top_y.to_bp_f64()).clamp(0.0, h_bp);
                dest_coords.entry(name.clone()).or_insert((p_idx, dx, dy));
            }
        }
        for o in &page.outlines {
            let mut oc = o.clone();
            oc.page_index = p_idx;
            all_outlines.push(oc);
        }
    }

    // Content streams first (they decide which glyphs each font needs), then the fonts.
    // Parse every font program the pages use up front, in parallel, in order of first use.
    {
        let mut tfms: Vec<String> = Vec::new();
        let mut seen: std::collections::HashSet<ferritex_core::FontKey> = std::collections::HashSet::new();
        for page in pages {
            for el in &page.elements {
                if let LayoutElement::GlyphRun { font, .. } = el {
                    if seen.insert(*font) {
                        let name = pf.run_tfm_name_pub(*font);
                        if !tfms.contains(&name) {
                            tfms.push(name);
                        }
                    }
                }
            }
        }
        pf.preload(&tfms);
    }
    let mut streams: Vec<(Vec<u8>, BTreeSet<usize>)> = Vec::with_capacity(pages.len());
    for page in pages {
        let mut used = BTreeSet::new();
        let w_bp = page.page_width.to_bp_f64();
        let h_bp = page.page_height.to_bp_f64();
        let bytes = build_page_content_stream(page, w_bp, h_bp, pf, &mut used, &xobj_map);
        streams.push((bytes, used));
    }
    let packed_streams = compress_page_streams(&streams);
    let (font_ids, base14_id) = pf.write_fonts(&mut pdf, &mut offsets);

    // Emit Page + Content Stream + `/Annots` Link objects
    for (p_idx, page) in pages.iter().enumerate() {
        let page_obj_id = page_obj_ids[p_idx];
        let stream_obj_id = stream_obj_ids[p_idx];

        let w_bp = page.page_width.to_bp_f64();
        let h_bp = page.page_height.to_bp_f64();
        let (_, used_fonts) = &streams[p_idx];
        let packed = &packed_streams[p_idx];
        let mut font_res_entries = String::new();
        for &fi in used_fonts {
            let _ = write!(font_res_entries, "/{} {} 0 R ", pf.alias(fi), font_ids[fi]);
        }
        if let Some(id) = base14_id {
            let _ = write!(font_res_entries, "/FB {id} 0 R ");
        }

        // Emit any `/Subtype /Link` annotations for this page
        let mut annot_ids = Vec::new();
        for el in &page.elements {
            if let LayoutElement::LinkAnnotation {
                x,
                top_y,
                width,
                height,
                target,
                border_rgba,
                ..
            } = el
            {
                let x0 = x.to_bp_f64();
                let x1 = x0 + width.to_bp_f64().max(1.0);
                let y1 = h_bp - top_y.to_bp_f64();
                let y0 = y1 - height.to_bp_f64().max(1.0);

                let border_spec = if let Some(bc) = border_rgba {
                    let r = ((bc >> 24) & 0xff) as f64 / 255.0;
                    let g = ((bc >> 16) & 0xff) as f64 / 255.0;
                    let b = ((bc >> 8) & 0xff) as f64 / 255.0;
                    format!("/Border [0 0 0.7] /C [{r:.3} {g:.3} {b:.3}]")
                } else {
                    String::from("/Border [0 0 0]")
                };

                let action_clause = match target {
                    LinkTarget::ExternalUrl(url) => {
                        let mut u_lit = String::new();
                        write_pdf_literal_bytes(&mut u_lit, url.as_bytes());
                        format!("/A << /Type /Action /S /URI /URI {u_lit} >>")
                    }
                    LinkTarget::InternalDest(dname) => {
                        let (tp_idx, dx, dy) = dest_coords
                            .get(dname)
                            .copied()
                            .unwrap_or((0, 0.0, h_bp));
                        let tp_obj = page_obj_ids.get(tp_idx).copied().unwrap_or(page_obj_id);
                        format!("/Dest [{tp_obj} 0 R /XYZ {dx:.2} {dy:.2} null]")
                    }
                };

                let aid = alloc_obj(&mut offsets);
                offsets[aid] = pdf.len();
                let adict = format!(
                    "{aid} 0 obj\n<< /Type /Annot /Subtype /Link /Rect [{x0:.2} {y0:.2} {x1:.2} {y1:.2}] {border_spec} {action_clause} >>\nendobj\n"
                );
                pdf.extend_from_slice(adict.as_bytes());
                annot_ids.push(aid);
            }
        }

        let xobj_clause = if xobj_res_entries.is_empty() {
            String::new()
        } else {
            format!(" /XObject << {xobj_res_entries}>>")
        };
        let annots_clause = if annot_ids.is_empty() {
            String::new()
        } else {
            let mut s = String::from(" /Annots [ ");
            for aid in annot_ids {
                let _ = write!(s, "{aid} 0 R ");
            }
            s.push(']');
            s
        };

        offsets[page_obj_id] = pdf.len();
        let page_dict = format!(
            "{page_obj_id} 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w_bp:.3} {h_bp:.3}] /Resources << /Font << {font_res_entries}>>{xobj_clause} >> /Contents {stream_obj_id} 0 R{annots_clause} >>\nendobj\n"
        );
        pdf.extend_from_slice(page_dict.as_bytes());

        offsets[stream_obj_id] = pdf.len();
        let hdr = format!(
            "{stream_obj_id} 0 obj\n<< /Length {} /Filter /FlateDecode >>\nstream\n",
            packed.len()
        );
        pdf.extend_from_slice(hdr.as_bytes());
        pdf.extend_from_slice(packed);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
    }

    // Emit PDF Bookmarks (`/Outlines`) if any sections/outlines exist
    let outlines_root_id = if !all_outlines.is_empty() && !page_obj_ids.is_empty() {
        let root_id = alloc_obj(&mut offsets);
        let item_ids: Vec<usize> = (0..all_outlines.len())
            .map(|_| alloc_obj(&mut offsets))
            .collect();

        offsets[root_id] = pdf.len();
        let root_dict = format!(
            "{root_id} 0 obj\n<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {} >>\nendobj\n",
            item_ids[0],
            item_ids[item_ids.len() - 1],
            item_ids.len()
        );
        pdf.extend_from_slice(root_dict.as_bytes());

        for (i, entry) in all_outlines.iter().enumerate() {
            let oid = item_ids[i];
            offsets[oid] = pdf.len();
            let mut title_lit = String::new();
            let ascii_title = sanitize_pdf_bookmark_title(&entry.title);
            write_pdf_literal_bytes(&mut title_lit, ascii_title.as_bytes());

            let (tp_idx, dx, dy) = dest_coords
                .get(&entry.dest)
                .copied()
                .unwrap_or((entry.page_index, 0.0, 750.0));
            let tp_obj = page_obj_ids
                .get(tp_idx)
                .copied()
                .unwrap_or(page_obj_ids[0]);

            let mut links = String::new();
            if i > 0 {
                let _ = write!(links, " /Prev {} 0 R", item_ids[i - 1]);
            }
            if i + 1 < item_ids.len() {
                let _ = write!(links, " /Next {} 0 R", item_ids[i + 1]);
            }
            let item_dict = format!(
                "{oid} 0 obj\n<< /Title {title_lit} /Parent {root_id} 0 R{links} /Dest [{tp_obj} 0 R /XYZ {dx:.2} {dy:.2} null] >>\nendobj\n"
            );
            pdf.extend_from_slice(item_dict.as_bytes());
        }
        Some(root_id)
    } else {
        None
    };

    // Obj 1: Catalog & Obj 2: Pages root
    offsets[1] = pdf.len();
    if let Some(oid) = outlines_root_id {
        let cat = format!(
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Outlines {oid} 0 R >>\nendobj\n"
        );
        pdf.extend_from_slice(cat.as_bytes());
    } else {
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    }

    offsets[2] = pdf.len();
    let mut kids = String::new();
    for pid in &page_obj_ids {
        let _ = write!(kids, "{pid} 0 R ");
    }
    let pages_dict = format!(
        "2 0 obj\n<< /Type /Pages /Kids [ {kids}] /Count {} >>\nendobj\n",
        pages.len()
    );
    pdf.extend_from_slice(pages_dict.as_bytes());

    // Cross-reference table
    let total_objs = offsets.len() - 1;
    let xref_offset = pdf.len();
    let xref_hdr = format!("xref\n0 {}\n0000000000 65535 f \n", total_objs + 1);
    pdf.extend_from_slice(xref_hdr.as_bytes());
    let mut row = *b"0000000000 00000 n \n";
    for &off in &offsets[1..] {
        let mut v = off;
        for d in (0..10).rev() {
            row[d] = b'0' + (v % 10) as u8;
            v /= 10;
        }
        pdf.extend_from_slice(&row);
    }

    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
        total_objs + 1
    );
    pdf.extend_from_slice(trailer.as_bytes());
    pdf
}

#[cfg(not(target_arch = "wasm32"))]
fn compress_page_streams(streams: &[(Vec<u8>, BTreeSet<usize>)]) -> Vec<Vec<u8>> {
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = streams.len().div_ceil(4).min(avail).min(8);
    if workers <= 1 || streams.len() < 6 {
        return streams
            .iter()
            .map(|(b, _)| ferritex_core::zlib_compress(b))
            .collect();
    }
    let chunk = streams.len().div_ceil(workers);
    std::thread::scope(|sc| {
        let handles: Vec<_> = streams
            .chunks(chunk)
            .map(|c| {
                sc.spawn(move || {
                    c.iter()
                        .map(|(b, _)| ferritex_core::zlib_compress(b))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().expect("page stream compress thread"))
            .collect()
    })
}

#[cfg(target_arch = "wasm32")]
fn compress_page_streams(streams: &[(Vec<u8>, BTreeSet<usize>)]) -> Vec<Vec<u8>> {
    streams
        .iter()
        .map(|(b, _)| ferritex_core::zlib_compress(b))
        .collect()
}

enum PreparedXObject {
    Jpeg(GraphicMetadata),
    Png(DecodedPngData),
    Pdf(ExtractedPdfForm),
}

fn prepare_xobject_asset(bytes: &[u8]) -> Option<PreparedXObject> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return decode_png_for_pdf(bytes).ok().map(PreparedXObject::Png);
    }
    let meta = inspect_graphic_bytes(bytes)?;
    match meta.format {
        GraphicFormat::Jpeg => Some(PreparedXObject::Jpeg(meta)),
        GraphicFormat::Png => decode_png_for_pdf(bytes).ok().map(PreparedXObject::Png),
        GraphicFormat::Pdf => extract_pdf_page_form(bytes).map(PreparedXObject::Pdf),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn prepare_xobject_assets(assets: &[(String, Arc<[u8]>)]) -> Vec<Option<PreparedXObject>> {
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = assets.len().min(avail).min(8);
    if workers <= 1 || assets.len() < 2 {
        return assets.iter().map(|(_, b)| prepare_xobject_asset(b)).collect();
    }
    let next_idx = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<PreparedXObject>>> =
        (0..assets.len()).map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|sc| {
        for _ in 0..workers {
            sc.spawn(|| loop {
                let i = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= assets.len() {
                    break;
                }
                let prep = prepare_xobject_asset(&assets[i].1);
                *results[i].lock().unwrap() = prep;
            });
        }
    });
    results
        .into_iter()
        .map(|m| m.into_inner().unwrap())
        .collect()
}

#[cfg(target_arch = "wasm32")]
fn prepare_xobject_assets(assets: &[(String, Arc<[u8]>)]) -> Vec<Option<PreparedXObject>> {
    assets.iter().map(|(_, b)| prepare_xobject_asset(b)).collect()
}

struct EmbeddedXObjectInfo {
    alias: String,
    obj_id: usize,
    /// `None` for `/Subtype /Image` (unit square `[0,1]x[0,1]`); `Some([x0, y0, x1, y1])` for `/Subtype /Form`.
    form_bbox_bp: Option<[f64; 4]>,
}

fn write_prepared_xobject(
    prep: PreparedXObject,
    bytes: &[u8],
    xobj_num: u32,
    font_res_entries: &str,
    pdf: &mut Vec<u8>,
    offsets: &mut Vec<usize>,
) -> EmbeddedXObjectInfo {
    let alias = format!("Im{xobj_num}");

    match prep {
        PreparedXObject::Jpeg(meta) => {
            let obj_id = offsets.len();
            offsets.push(pdf.len());
            let cs = match meta.color_components {
                1 => "/DeviceGray",
                4 => "/DeviceCMYK",
                _ => "/DeviceRGB",
            };
            // Adobe (Photoshop) CMYK JPEGs store inverted samples.
            let decode = if meta.jpeg_adobe_inverted_cmyk {
                " /Decode [1 0 1 0 1 0 1 0]"
            } else {
                ""
            };
            let hdr = format!(
                "{obj_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {cs}{decode} /BitsPerComponent {} /Filter /DCTDecode /Length {} >>\nstream\n",
                meta.pixel_width,
                meta.pixel_height,
                meta.bits_per_component.max(8),
                bytes.len()
            );
            pdf.extend_from_slice(hdr.as_bytes());
            pdf.extend_from_slice(bytes);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");
            EmbeddedXObjectInfo {
                alias,
                obj_id,
                form_bbox_bp: None,
            }
        }
        PreparedXObject::Png(png) => {
            let smask_ref = png.smask.as_ref().map(|m| {
                let smask_id = offsets.len();
                offsets.push(pdf.len());
                write_png_image_object(pdf, smask_id, png.width, png.height, "/DeviceGray", "", m);
                format!(" /SMask {smask_id} 0 R")
            });
            let cs_spec = match (&png.palette, png.color.colors) {
                (Some(pal), 1) => {
                    let max_idx = (pal.len() / 3).saturating_sub(1);
                    let mut hex = String::with_capacity(pal.len() * 2 + 2);
                    hex.push('<');
                    for &b in pal {
                        let _ = write!(hex, "{b:02X}");
                    }
                    hex.push('>');
                    format!("[ /Indexed /DeviceRGB {max_idx} {hex} ]")
                }
                (_, 1) => String::from("/DeviceGray"),
                _ => String::from("/DeviceRGB"),
            };
            let extra = smask_ref.unwrap_or_default();
            let obj_id = offsets.len();
            offsets.push(pdf.len());
            write_png_image_object(
                pdf, obj_id, png.width, png.height, &cs_spec, &extra, &png.color,
            );
            EmbeddedXObjectInfo {
                alias,
                obj_id,
                form_bbox_bp: None,
            }
        }
        PreparedXObject::Pdf(form) => {
            let obj_id = offsets.len();
            offsets.push(pdf.len());
            let [x0, y0, x1, y1] = form.bbox_bp;
            let hdr = format!(
                "{obj_id} 0 obj\n<< /Type /XObject /Subtype /Form /FormType 1 /BBox [{x0:.3} {y0:.3} {x1:.3} {y1:.3}] /Resources << /Font << {font_res_entries}>> >> /Length {} >>\nstream\n",
                form.content_stream.len()
            );
            pdf.extend_from_slice(hdr.as_bytes());
            pdf.extend_from_slice(&form.content_stream);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");
            EmbeddedXObjectInfo {
                alias,
                obj_id,
                form_bbox_bp: Some(form.bbox_bp),
            }
        }
    }
}

/// Write one `/FlateDecode` image XObject for decoded PNG samples.
fn write_png_image_object(
    pdf: &mut Vec<u8>,
    obj_id: usize,
    width: u32,
    height: u32,
    color_space: &str,
    extra: &str,
    img: &ferritex_core::graphics::PdfImageData,
) {
    let bpc = img.bits_per_component;
    let parms = if img.png_predictor {
        format!(
            " /DecodeParms << /Predictor 15 /Colors {} /BitsPerComponent {bpc} /Columns {width} >>",
            img.colors
        )
    } else {
        String::new()
    };
    let hdr = format!(
        "{obj_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace {color_space} /BitsPerComponent {bpc}{extra} /Filter /FlateDecode{parms} /Length {} >>\nstream\n",
        img.zlib.len()
    );
    pdf.extend_from_slice(hdr.as_bytes());
    pdf.extend_from_slice(&img.zlib);
    pdf.extend_from_slice(b"\nendstream\nendobj\n");
}

fn sanitize_pdf_bookmark_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\u{2013}' | '\u{2014}' => out.push('-'),
            '\u{0151}' => out.push('o'),
            '\u{00e9}' | '\u{00e8}' => out.push('e'),
            '\u{00f6}' => out.push('o'),
            '\u{00e1}' => out.push('a'),
            '\u{00f3}' => out.push('o'),
            '\u{0141}' => out.push('L'),
            '\u{0142}' => out.push('l'),
            c if c.is_ascii() => out.push(c),
            _ => {}
        }
    }
    out
}


fn build_page_content_stream(
    page: &ShippedPage,
    page_w_bp: f64,
    page_h_bp: f64,
    pf: &mut pdffonts::PdfFonts,
    used_fonts: &mut BTreeSet<usize>,
    xobj_map: &HashMap<String, EmbeddedXObjectInfo>,
) -> Vec<u8> {
    let mut s = String::with_capacity(page.elements.len() * 64 + 128);
    if let Some(bg) = page.page_bg_rgba {
        s.push_str("q\n");
        push_pdf_rgb(&mut s, bg);
        let _ = writeln!(s, "0 0 {page_w_bp:.3} {page_h_bp:.3} re f\nQ");
    }
    let mut cur_color = 0x0000_00ffu32;
    s.push_str("0 0 0 rg 0 0 0 RG\n");

    for el in &page.elements {
        match el {
            LayoutElement::GlyphRun {
                x,
                baseline_y,
                text,
                font,
                color_rgba,
                ..
            } => {
                if *color_rgba != cur_color {
                    cur_color = *color_rgba;
                    push_pdf_rgb(&mut s, cur_color);
                }
                let x_bp = x.to_bp_f64();
                let y_bp = page_h_bp - baseline_y.to_bp_f64();
                pf.emit_run(&mut s, used_fonts, *font, text, x_bp, y_bp);
            }
            LayoutElement::Rule {
                x,
                top_y,
                width,
                height,
                color_rgba,
                ..
            } => {
                if *color_rgba != cur_color {
                    cur_color = *color_rgba;
                    push_pdf_rgb(&mut s, cur_color);
                }
                let x_bp = x.to_bp_f64();
                let h_bp = height.to_bp_f64().max(0.25);
                let y_bp = page_h_bp - top_y.to_bp_f64() - h_bp;
                let w_bp = width.to_bp_f64().max(0.25);
                push_f3(&mut s, x_bp);
                s.push(' ');
                push_f3(&mut s, y_bp);
                s.push(' ');
                push_f3(&mut s, w_bp);
                s.push(' ');
                push_f3(&mut s, h_bp);
                s.push_str(" re f\n");
            }
            LayoutElement::Image {
                x,
                top_y,
                width,
                height,
                asset_path,
                ..
            } => {
                let x_bp = x.to_bp_f64();
                let w_bp = width.to_bp_f64().max(1.0);
                let h_bp = height.to_bp_f64().max(1.0);
                let bottom_y_bp = page_h_bp - top_y.to_bp_f64() - h_bp;

                if let Some(info) = xobj_map.get(asset_path) {
                    if let Some([bx0, by0, bx1, by1]) = info.form_bbox_bp {
                        let bw = (bx1 - bx0).abs().max(1.0);
                        let bh = (by1 - by0).abs().max(1.0);
                        let sx = w_bp / bw;
                        let sy = h_bp / bh;
                        let tx = x_bp - bx0 * sx;
                        let ty = bottom_y_bp - by0 * sy;
                        let _ = writeln!(
                            s,
                            "q {sx:.5} 0 0 {sy:.5} {tx:.3} {ty:.3} cm /{} Do Q",
                            info.alias
                        );
                    } else {
                        let _ = writeln!(
                            s,
                            "q {w_bp:.3} 0 0 {h_bp:.3} {x_bp:.3} {bottom_y_bp:.3} cm /{} Do Q",
                            info.alias
                        );
                    }
                } else {
                    // Clean fallback frame if asset was not found on disk
                    let _ = writeln!(
                        s,
                        "q 0.96 0.97 0.99 rg 0.6 0.65 0.72 RG 0.6 w {x_bp:.3} {bottom_y_bp:.3} {w_bp:.3} {h_bp:.3} re B Q"
                    );
                }
            }
            LayoutElement::VectorGraphic { x, top_y, ops, .. } => {
                let ox = x.to_bp_f64();
                let oy = top_y.to_bp_f64();
                emit_pdf_vector_ops(&mut s, ox, oy, page_h_bp, ops);
            }
            LayoutElement::LinkAnnotation { .. } | LayoutElement::Destination { .. } => {}
        }
    }

    s.into_bytes()
}

fn emit_pdf_vector_ops(s: &mut String, ox: f64, oy: f64, page_h_bp: f64, ops: &[VectorOp]) {
    let to_pdf = |rel_x: Scaled, rel_y: Scaled| -> (f64, f64) {
        (ox + rel_x.to_bp_f64(), page_h_bp - (oy + rel_y.to_bp_f64()))
    };

    for op in ops {
        match op {
            VectorOp::RawPdfLiteral(raw) => {
                s.push_str(raw);
                s.push('\n');
            }
            VectorOp::Path {
                points,
                closed,
                stroke_rgba,
                fill_rgba,
                line_width,
                dash,
                arrow,
            } => {
                if points.is_empty() || (stroke_rgba.is_none() && fill_rgba.is_none()) {
                    continue;
                }
                s.push_str("q\n");
                let lw = line_width.to_bp_f64().max(0.2);
                let _ = writeln!(s, "{lw:.3} w {}", pdf_dash_op(*dash));
                if let Some(sc) = stroke_rgba {
                    push_pdf_stroke_only(s, *sc);
                }
                if let Some(fc) = fill_rgba {
                    push_pdf_fill_only(s, *fc);
                }
                for (i, &(px, py)) in points.iter().enumerate() {
                    let (x, y) = to_pdf(px, py);
                    if i == 0 {
                        let _ = writeln!(s, "{x:.3} {y:.3} m");
                    } else {
                        let _ = writeln!(s, "{x:.3} {y:.3} l");
                    }
                }
                if *closed {
                    s.push_str("h ");
                }
                s.push_str(pdf_paint_op(stroke_rgba.is_some(), fill_rgba.is_some()));
                s.push('\n');

                if let Some(sc) = stroke_rgba {
                    if points.len() >= 2 && *arrow != ArrowKind::None {
                        let p0 = to_pdf(points[0].0, points[0].1);
                        let p1 = to_pdf(points[1].0, points[1].1);
                        let pn_1 = to_pdf(points[points.len() - 2].0, points[points.len() - 2].1);
                        let pn = to_pdf(points[points.len() - 1].0, points[points.len() - 1].1);
                        emit_pdf_arrows(s, *arrow, p0, p1, pn_1, pn, lw, *sc);
                    }
                }
                s.push_str("Q\n");
            }
            VectorOp::CubicBezier {
                start,
                c1,
                c2,
                end,
                stroke_rgba,
                line_width,
                dash,
                arrow,
            } => {
                let Some(sc) = stroke_rgba else {
                    continue;
                };
                s.push_str("q\n");
                let lw = line_width.to_bp_f64().max(0.2);
                let _ = writeln!(s, "{lw:.3} w {}", pdf_dash_op(*dash));
                push_pdf_stroke_only(s, *sc);
                let p0 = to_pdf(start.0, start.1);
                let p1 = to_pdf(c1.0, c1.1);
                let p2 = to_pdf(c2.0, c2.1);
                let p3 = to_pdf(end.0, end.1);
                let _ = writeln!(
                    s,
                    "{:.3} {:.3} m {:.3} {:.3} {:.3} {:.3} {:.3} {:.3} c S",
                    p0.0, p0.1, p1.0, p1.1, p2.0, p2.1, p3.0, p3.1
                );
                if *arrow != ArrowKind::None {
                    emit_pdf_arrows(s, *arrow, p0, p1, p2, p3, lw, *sc);
                }
                s.push_str("Q\n");
            }
            VectorOp::Rect {
                x,
                y,
                width,
                height,
                corner_radius,
                stroke_rgba,
                fill_rgba,
                line_width,
                dash,
            } => {
                if stroke_rgba.is_none() && fill_rgba.is_none() {
                    continue;
                }
                s.push_str("q\n");
                let lw = line_width.to_bp_f64().max(0.2);
                let _ = writeln!(s, "{lw:.3} w {}", pdf_dash_op(*dash));
                if let Some(sc) = stroke_rgba {
                    push_pdf_stroke_only(s, *sc);
                }
                if let Some(fc) = fill_rgba {
                    push_pdf_fill_only(s, *fc);
                }
                let (x0, y_top) = to_pdf(*x, *y);
                let w = width.to_bp_f64();
                let h = height.to_bp_f64();
                let y0 = y_top - h;
                let r = corner_radius.to_bp_f64().min(w * 0.5).min(h * 0.5);
                let paint = pdf_paint_op(stroke_rgba.is_some(), fill_rgba.is_some());

                if r <= 0.2 {
                    let _ = writeln!(s, "{x0:.3} {y0:.3} {w:.3} {h:.3} re {paint}");
                } else {
                    let k = 0.55228475 * r;
                    let x1 = x0 + w;
                    let y1 = y0 + h;
                    let _ = writeln!(s, "{:.3} {y0:.3} m", x0 + r);
                    let _ = writeln!(s, "{:.3} {y0:.3} l", x1 - r);
                    let _ = writeln!(
                        s,
                        "{:.3} {y0:.3} {x1:.3} {:.3} {x1:.3} {:.3} c",
                        x1 - r + k,
                        y0 + r - k,
                        y0 + r
                    );
                    let _ = writeln!(s, "{x1:.3} {:.3} l", y1 - r);
                    let _ = writeln!(
                        s,
                        "{x1:.3} {:.3} {:.3} {y1:.3} {:.3} {y1:.3} c",
                        y1 - r + k,
                        x1 - r + k,
                        x1 - r
                    );
                    let _ = writeln!(s, "{:.3} {y1:.3} l", x0 + r);
                    let _ = writeln!(
                        s,
                        "{:.3} {y1:.3} {x0:.3} {:.3} {x0:.3} {:.3} c",
                        x0 + r - k,
                        y1 - r + k,
                        y1 - r
                    );
                    let _ = writeln!(s, "{x0:.3} {:.3} l", y0 + r);
                    let _ = writeln!(
                        s,
                        "{x0:.3} {:.3} {:.3} {y0:.3} {:.3} {y0:.3} c h {paint}",
                        y0 + r - k,
                        x0 + r - k,
                        x0 + r
                    );
                }
                s.push_str("Q\n");
            }
            VectorOp::Ellipse {
                cx,
                cy,
                rx,
                ry,
                stroke_rgba,
                fill_rgba,
                line_width,
                dash,
            } => {
                if stroke_rgba.is_none() && fill_rgba.is_none() {
                    continue;
                }
                s.push_str("q\n");
                let lw = line_width.to_bp_f64().max(0.2);
                let _ = writeln!(s, "{lw:.3} w {}", pdf_dash_op(*dash));
                if let Some(sc) = stroke_rgba {
                    push_pdf_stroke_only(s, *sc);
                }
                if let Some(fc) = fill_rgba {
                    push_pdf_fill_only(s, *fc);
                }
                let (x, y) = to_pdf(*cx, *cy);
                let a = rx.to_bp_f64();
                let b = ry.to_bp_f64();
                let kx = 0.55228475 * a;
                let ky = 0.55228475 * b;
                let paint = pdf_paint_op(stroke_rgba.is_some(), fill_rgba.is_some());
                let _ = writeln!(s, "{:.3} {y:.3} m", x + a);
                let _ = writeln!(
                    s,
                    "{:.3} {:.3} {:.3} {:.3} {x:.3} {:.3} c",
                    x + a,
                    y + ky,
                    x + kx,
                    y + b,
                    y + b
                );
                let _ = writeln!(
                    s,
                    "{:.3} {:.3} {:.3} {:.3} {:.3} {y:.3} c",
                    x - kx,
                    y + b,
                    x - a,
                    y + ky,
                    x - a
                );
                let _ = writeln!(
                    s,
                    "{:.3} {:.3} {:.3} {:.3} {x:.3} {:.3} c",
                    x - a,
                    y - ky,
                    x - kx,
                    y - b,
                    y - b
                );
                let _ = writeln!(
                    s,
                    "{:.3} {:.3} {:.3} {:.3} {:.3} {y:.3} c h {paint}",
                    x + kx,
                    y - b,
                    x + a,
                    y - ky,
                    x + a
                );
                s.push_str("Q\n");
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_pdf_arrows(
    s: &mut String,
    arrow: ArrowKind,
    p_start: (f64, f64),
    p_after_start: (f64, f64),
    p_before_end: (f64, f64),
    p_end: (f64, f64),
    lw: f64,
    rgba: u32,
) {
    push_pdf_fill_only(s, rgba);
    let head_len = (4.2 + lw * 1.6).min(8.5);
    let head_half_w = head_len * 0.44;

    let draw_tip = |s: &mut String, from: (f64, f64), tip: (f64, f64)| {
        let dx = tip.0 - from.0;
        let dy = tip.1 - from.1;
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            return;
        }
        let ux = dx / len;
        let uy = dy / len;
        let bx = tip.0 - ux * head_len;
        let by = tip.1 - uy * head_len;
        let nx = -uy * head_half_w;
        let ny = ux * head_half_w;
        let _ = writeln!(
            s,
            "{:.3} {:.3} m {:.3} {:.3} l {:.3} {:.3} l h f",
            tip.0,
            tip.1,
            bx + nx,
            by + ny,
            bx - nx,
            by - ny
        );
    };

    match arrow {
        ArrowKind::End => draw_tip(s, p_before_end, p_end),
        ArrowKind::Start => draw_tip(s, p_after_start, p_start),
        ArrowKind::Both => {
            draw_tip(s, p_after_start, p_start);
            draw_tip(s, p_before_end, p_end);
        }
        ArrowKind::BarEnd => {
            draw_tip(s, p_before_end, p_end);
            let dx = p_after_start.0 - p_start.0;
            let dy = p_after_start.1 - p_start.1;
            let len = (dx * dx + dy * dy).sqrt();
            if len > 1e-3 {
                let nx = (-dy / len) * head_half_w;
                let ny = (dx / len) * head_half_w;
                let _ = writeln!(
                    s,
                    "[] 0 d {:.3} {:.3} m {:.3} {:.3} l S",
                    p_start.0 + nx,
                    p_start.1 + ny,
                    p_start.0 - nx,
                    p_start.1 - ny
                );
            }
        }
        ArrowKind::None => {}
    }
}

fn pdf_dash_op(dash: DashStyle) -> &'static str {
    match dash {
        DashStyle::Solid => "[] 0 d",
        DashStyle::Dashed => "[4 2.5] 0 d",
        DashStyle::Dotted => "[1.2 2] 0 d",
        DashStyle::DashDotted => "[4 2 1.2 2] 0 d",
    }
}

fn pdf_paint_op(stroke: bool, fill: bool) -> &'static str {
    match (stroke, fill) {
        (true, true) => "B",
        (true, false) => "S",
        (false, true) => "f",
        (false, false) => "n",
    }
}

fn push_pdf_stroke_only(out: &mut String, rgba: u32) {
    let r = ((rgba >> 24) & 0xff) as f64 / 255.0;
    let g = ((rgba >> 16) & 0xff) as f64 / 255.0;
    let b = ((rgba >> 8) & 0xff) as f64 / 255.0;
    let _ = writeln!(out, "{r:.3} {g:.3} {b:.3} RG");
}

fn push_pdf_fill_only(out: &mut String, rgba: u32) {
    let r = ((rgba >> 24) & 0xff) as f64 / 255.0;
    let g = ((rgba >> 16) & 0xff) as f64 / 255.0;
    let b = ((rgba >> 8) & 0xff) as f64 / 255.0;
    let _ = writeln!(out, "{r:.3} {g:.3} {b:.3} rg");
}

fn write_pdf_literal_bytes(out: &mut String, bytes: &[u8]) {
    out.push('(');
    for &b in bytes {
        match b {
            b'(' => out.push_str("\\("),
            b')' => out.push_str("\\)"),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7e => out.push(b as char),
            other => {
                let _ = write!(out, "\\{other:03o}");
            }
        }
    }
    out.push(')');
}

fn push_pdf_rgb(out: &mut String, rgba: u32) {
    let r = ((rgba >> 24) & 0xff) as f64 / 255.0;
    let g = ((rgba >> 16) & 0xff) as f64 / 255.0;
    let b = ((rgba >> 8) & 0xff) as f64 / 255.0;
    push_f3(out, r);
    out.push(' ');
    push_f3(out, g);
    out.push(' ');
    push_f3(out, b);
    out.push_str(" rg ");
    push_f3(out, r);
    out.push(' ');
    push_f3(out, g);
    out.push(' ');
    push_f3(out, b);
    out.push_str(" RG\n");
}

#[inline]
pub(crate) fn push_u64(s: &mut String, mut n: u64) {
    if n == 0 {
        s.push('0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut pos = buf.len();
    while n > 0 {
        pos -= 1;
        buf[pos] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    s.push_str(core::str::from_utf8(&buf[pos..]).unwrap());
}

#[inline]
pub(crate) fn push_i64(s: &mut String, n: i64) {
    if n < 0 {
        s.push('-');
        push_u64(s, n.unsigned_abs());
    } else {
        push_u64(s, n as u64);
    }
}

#[inline]
pub(crate) fn push_f3(s: &mut String, v: f64) {
    if !v.is_finite() || v.abs() > 1e12 {
        let _ = write!(s, "{v:.3}");
        return;
    }
    let mut scaled = (v * 1000.0).round() as i64;
    if scaled < 0 {
        s.push('-');
        scaled = -scaled;
    }
    let u = scaled as u64;
    push_u64(s, u / 1000);
    let frac = (u % 1000) as usize;
    s.push('.');
    s.push((b'0' + (frac / 100) as u8) as char);
    s.push((b'0' + ((frac / 10) % 10) as u8) as char);
    s.push((b'0' + (frac % 10) as u8) as char);
}

fn win_ansi_byte(ch: char) -> Option<u8> {
    match ch {
        '\x20'..='\x7e' => Some(ch as u8),
        '\u{00df}' => Some(0xdf),
        '\u{00e0}' => Some(0xe0),
        '\u{00e1}' => Some(0xe1),
        '\u{00e2}' => Some(0xe2),
        '\u{00e3}' => Some(0xe3),
        '\u{00e4}' => Some(0xe4),
        '\u{00e5}' => Some(0xe5),
        '\u{00e6}' => Some(0xe6),
        '\u{00e7}' => Some(0xe7),
        '\u{00e8}' => Some(0xe8),
        '\u{00e9}' => Some(0xe9),
        '\u{00ea}' => Some(0xea),
        '\u{00eb}' => Some(0xeb),
        '\u{00ec}' => Some(0xec),
        '\u{00ed}' => Some(0xed),
        '\u{00ee}' => Some(0xee),
        '\u{00ef}' => Some(0xef),
        '\u{00f1}' => Some(0xf1),
        '\u{00f2}' => Some(0xf2),
        '\u{00f3}' => Some(0xf3),
        '\u{00f4}' => Some(0xf4),
        '\u{00f5}' => Some(0xf5),
        '\u{00f6}' => Some(0xf6),
        '\u{00f8}' => Some(0xf8),
        '\u{00f9}' => Some(0xf9),
        '\u{00fa}' => Some(0xfa),
        '\u{00fb}' => Some(0xfb),
        '\u{00fc}' => Some(0xfc),
        '\u{0153}' => Some(0x9c),
        '\u{0152}' => Some(0x8c),
        '\u{0161}' => Some(0x9a),
        '\u{0160}' => Some(0x8a),
        '\u{017e}' => Some(0x9e),
        '\u{017d}' => Some(0x8e),
        '\u{2013}' => Some(0x96),
        '\u{2014}' => Some(0x97),
        '\u{2018}' => Some(0x91),
        '\u{2019}' => Some(0x92),
        '\u{201c}' => Some(0x93),
        '\u{201d}' => Some(0x94),
        '\u{2020}' => Some(0x86),
        '\u{2021}' => Some(0x87),
        '\u{2022}' => Some(0x95),
        '\u{2026}' => Some(0x85),
        '\u{00b0}' => Some(0xb0),
        '\u{00b1}' => Some(0xb1),
        '\u{00b2}' => Some(0xb2),
        '\u{00b3}' => Some(0xb3),
        '\u{00b5}' => Some(0xb5),
        '\u{00d7}' => Some(0xd7),
        '\u{00f7}' => Some(0xf7),
        '\u{00ac}' => Some(0xac),
        '\u{00a7}' => Some(0xa7),
        '\u{00b6}' => Some(0xb6),
        _ => None,
    }
}
