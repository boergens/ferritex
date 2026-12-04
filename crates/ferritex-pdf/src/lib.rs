mod glyph_unicode;
mod glyphs;
mod pdffonts;
mod type1;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::Arc;

use ferritex_core::{
    decode_png_for_pdf, extract_pdf_page_form_num, inspect_graphic_bytes, ArrowKind, DashStyle,
    DecodedPngData, FontKey, GraphicFormat, GraphicMetadata, LinkTarget, OutlineEntry, Scaled,
    VectorOp,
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
    #[cfg(not(target_arch = "wasm32"))]
    let parallel_pages = pages.len() >= 12;
    #[cfg(target_arch = "wasm32")]
    let parallel_pages = false;
    write_pdf_inner_mode(pages, pf, vfs, parallel_pages)
}

fn write_pdf_inner_mode(
    pages: &[ShippedPage],
    pf: &mut pdffonts::PdfFonts,
    vfs: Option<&dyn VirtualFileSystem>,
    parallel_pages: bool,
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

    // Pre-scan all pages for:
    //  1) Unique external graphics (`PNG`, `JPEG`, and `.pdf` Form XObjects)
    //  2) Named destinations (`\label`, `\section`, `\bibitem`, `\pdfdest`)
    //  3) Hierarchical PDF Bookmarks (`/Outlines`)
    let mut xobj_map: XObjMap = HashMap::new();
    let mut xobj_res_entries = String::new();
    let mut next_xobj_num = 1u32;

    if let Some(v) = vfs {
        let mut seen_assets: HashSet<(&str, u32)> = HashSet::new();
        let mut file_cache: HashMap<&str, Arc<[u8]>> = HashMap::new();
        let mut todo_assets: Vec<(String, u32, Arc<[u8]>)> = Vec::new();
        for page in pages {
            for el in &page.elements {
                if let LayoutElement::Image {
                    asset_path,
                    page_num,
                    ..
                } = el
                {
                    let pno = (*page_num).max(1);
                    if seen_assets.insert((asset_path.as_str(), pno)) {
                        let bytes_opt = if let Some(b) = file_cache.get(asset_path.as_str()) {
                            Some(b.clone())
                        } else if let Some(b) = v.read_file(asset_path) {
                            file_cache.insert(asset_path.as_str(), b.clone());
                            Some(b)
                        } else {
                            None
                        };
                        if let Some(bytes) = bytes_opt {
                            todo_assets.push((asset_path.clone(), pno, bytes));
                        }
                    }
                }
            }
        }
        let prepared = prepare_xobject_assets(&todo_assets);
        for ((asset_path, pno, bytes), prep_opt) in todo_assets.into_iter().zip(prepared) {
            let Some(prep) = prep_opt else { continue };
            let info = write_prepared_xobject(
                prep,
                &bytes,
                next_xobj_num,
                &mut pdf,
                &mut offsets,
            );
            let _ = write!(xobj_res_entries, "/{} {} 0 R ", info.alias, info.obj_id);
            xobj_map.entry(asset_path).or_default().push((pno, info));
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
    // For `< 12` pages, run zero-overhead single-threaded resolution + stream building;
    // for `>= 12` pages on native targets, Phase 1 scans chunks in parallel to pre-resolve
    // every unique `(FontKey, char)` in deterministic page `0..N` order, and Phase 2 fuses
    // read-only stream building + `zlib_compress` in parallel across up to 16 threads!
    let packed_and_used: Vec<(Vec<u8>, BTreeSet<usize>)> =
        build_and_compress_all_pages(pages, pf, &xobj_map, parallel_pages);
    let (font_ids, base14_id) = pf.write_fonts(&mut pdf, &mut offsets);

    // Emit Page + Content Stream + `/Annots` Link objects
    for (p_idx, page) in pages.iter().enumerate() {
        let page_obj_id = page_obj_ids[p_idx];
        let stream_obj_id = stream_obj_ids[p_idx];

        let w_bp = page.page_width.to_bp_f64();
        let h_bp = page.page_height.to_bp_f64();
        let (packed, used_fonts) = &packed_and_used[p_idx];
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

fn build_and_compress_pages_serial(
    pages: &[ShippedPage],
    pf: &mut pdffonts::PdfFonts,
    xobj_map: &XObjMap,
) -> Vec<(Vec<u8>, BTreeSet<usize>)> {
    let mut tfms: Vec<String> = Vec::new();
    let mut seen: HashSet<FontKey> = HashSet::new();
    for page in pages {
        for el in &page.elements {
            if let LayoutElement::GlyphRun { font, .. } = el {
                if seen.insert(*font) {
                    pf.collect_preload_tfms(*font, &mut tfms);
                }
            }
        }
    }
    pf.preload(&tfms);

    let mut raw_streams: Vec<(Vec<u8>, BTreeSet<usize>)> = Vec::with_capacity(pages.len());
    for page in pages {
        let mut used = BTreeSet::new();
        let w_bp = page.page_width.to_bp_f64();
        let h_bp = page.page_height.to_bp_f64();
        let bytes = build_page_content_stream(page, w_bp, h_bp, pf, &mut used, xobj_map);
        raw_streams.push((bytes, used));
    }
    let compressed = compress_page_streams(&raw_streams);
    compressed
        .into_iter()
        .zip(raw_streams)
        .map(|(packed, (_, used))| (packed, used))
        .collect()
}

#[cfg(not(target_arch = "wasm32"))]
fn build_and_compress_all_pages(
    pages: &[ShippedPage],
    pf: &mut pdffonts::PdfFonts,
    xobj_map: &XObjMap,
    parallel_pages: bool,
) -> Vec<(Vec<u8>, BTreeSet<usize>)> {
    if !parallel_pages || pages.len() < 12 {
        return build_and_compress_pages_serial(pages, pf, xobj_map);
    }
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = pages.len().div_ceil(8).min(avail).min(16);
    if workers <= 1 {
        return build_and_compress_pages_serial(pages, pf, xobj_map);
    }

    // Phase 1: Scan page chunks in parallel to collect first-occurrence `FontKey`s and
    // `(FontKey, char)` requests per chunk.
    let chunk_scans: Vec<(Vec<FontKey>, Vec<(FontKey, char)>)> = ferritex_core::par_chunks(
        pages,
        workers,
        ferritex_core::WORKER_STACK_SMALL,
        |_, chunk| {
            let mut seen_keys: HashSet<FontKey> = HashSet::with_capacity(32);
            let mut ordered_keys: Vec<FontKey> = Vec::with_capacity(32);
            let mut seen_glyphs: HashSet<(FontKey, char)> = HashSet::with_capacity(512);
            let mut ordered_glyphs: Vec<(FontKey, char)> = Vec::with_capacity(512);
            for page in chunk {
                for el in &page.elements {
                    if let LayoutElement::GlyphRun { font, text, .. } = el {
                        if seen_keys.insert(*font) {
                            ordered_keys.push(*font);
                        }
                        if font.size_sp.to_bp_f64() > 0.0 && !text.is_empty() {
                            for ch in text.chars() {
                                if ch != ' ' && seen_glyphs.insert((*font, ch)) {
                                    ordered_glyphs.push((*font, ch));
                                }
                            }
                        }
                    }
                }
            }
            (ordered_keys, ordered_glyphs)
        },
    );

    // Deterministically preload TFMs/PFBs and assign glyph codes in exact page `0..N` order!
    let mut tfms: Vec<String> = Vec::new();
    let mut global_preload_keys: HashSet<FontKey> = HashSet::with_capacity(64);
    for (keys, _) in &chunk_scans {
        for &k in keys {
            if global_preload_keys.insert(k) {
                pf.collect_preload_tfms(k, &mut tfms);
            }
        }
    }
    pf.preload(&tfms);

    let mut global_loaded_keys: HashSet<FontKey> = HashSet::with_capacity(64);
    let mut global_seen_glyphs: HashSet<(FontKey, char)> = HashSet::with_capacity(1024);
    for (keys, glyphs) in &chunk_scans {
        for &k in keys {
            if global_loaded_keys.insert(k) {
                pf.ensure_key_loaded(k);
            }
        }
        for &(k, ch) in glyphs {
            if global_seen_glyphs.insert((k, ch)) {
                pf.ensure_glyph_resolved(k, ch);
            }
        }
    }

    // Phase 2: Borrow `pf: &PdfFonts` immutably and fuse `build_page_content_stream_readonly`
    // + `zlib_compress` across up to 16 worker threads!
    let pf_ref: &pdffonts::PdfFonts = &*pf;
    ferritex_core::par_chunks(
        pages,
        workers,
        ferritex_core::WORKER_STACK_SMALL,
        |_, chunk| {
            let mut out = Vec::with_capacity(chunk.len());
            for page in chunk {
                let mut used = BTreeSet::new();
                let w_bp = page.page_width.to_bp_f64();
                let h_bp = page.page_height.to_bp_f64();
                let raw = build_page_content_stream_readonly(
                    page, w_bp, h_bp, pf_ref, &mut used, xobj_map,
                );
                let packed = ferritex_core::zlib_compress(&raw);
                out.push((packed, used));
            }
            out
        },
    )
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(target_arch = "wasm32")]
fn build_and_compress_all_pages(
    pages: &[ShippedPage],
    pf: &mut pdffonts::PdfFonts,
    xobj_map: &XObjMap,
    _parallel_pages: bool,
) -> Vec<(Vec<u8>, BTreeSet<usize>)> {
    build_and_compress_pages_serial(pages, pf, xobj_map)
}

#[cfg(not(target_arch = "wasm32"))]
fn compress_page_streams(streams: &[(Vec<u8>, BTreeSet<usize>)]) -> Vec<Vec<u8>> {
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = streams.len().div_ceil(4).min(avail).min(16);
    if workers <= 1 || streams.len() < 6 {
        return streams
            .iter()
            .map(|(b, _)| ferritex_core::zlib_compress(b))
            .collect();
    }
    ferritex_core::par_chunks(
        streams,
        workers,
        ferritex_core::WORKER_STACK_SMALL,
        |_, c| {
            c.iter()
                .map(|(b, _)| ferritex_core::zlib_compress(b))
                .collect::<Vec<_>>()
        },
    )
    .into_iter()
    .flatten()
    .collect()
}

#[cfg(target_arch = "wasm32")]
fn compress_page_streams(streams: &[(Vec<u8>, BTreeSet<usize>)]) -> Vec<Vec<u8>> {
    streams
        .iter()
        .map(|(b, _)| ferritex_core::zlib_compress(b))
        .collect()
}

struct PdfTemplate {
    bytes: Vec<u8>,
    /// Sorted `(byte_pos_in_bytes, relative_slot)` markers where `{base_obj_id + slot} 0 R` is emitted.
    refs: Vec<(usize, usize)>,
}

impl PdfTemplate {
    fn stamp_into(&self, base_obj_id: usize, out: &mut Vec<u8>) {
        let mut last = 0usize;
        let mut num_buf = [0u8; 20];
        for &(pos, slot) in &self.refs {
            out.extend_from_slice(&self.bytes[last..pos]);
            let mut n = base_obj_id + slot;
            let mut p = num_buf.len();
            if n == 0 {
                p -= 1;
                num_buf[p] = b'0';
            } else {
                while n > 0 {
                    p -= 1;
                    num_buf[p] = b'0' + (n % 10) as u8;
                    n /= 10;
                }
            }
            out.extend_from_slice(&num_buf[p..]);
            out.extend_from_slice(b" 0 R");
            last = pos + 1;
        }
        out.extend_from_slice(&self.bytes[last..]);
    }
}

enum PreparedPdfResObj {
    Body(PdfTemplate),
    Stream { dict: PdfTemplate, data: Vec<u8> },
    Null,
}

struct PreparedPdfXObject {
    bbox_bp: [f64; 4],
    packed_content: Vec<u8>,
    resources_dict: Option<PdfTemplate>,
    group_dict: Option<PdfTemplate>,
    objects: Vec<PreparedPdfResObj>,
}

enum PreparedXObject {
    Jpeg(GraphicMetadata),
    Png(DecodedPngData),
    Pdf(PreparedPdfXObject),
}

fn prepare_pdf_xobject(bytes: &[u8], page_num: u32) -> Option<PreparedPdfXObject> {
    let form = extract_pdf_page_form_num(bytes, page_num)?;
    let packed_content = ferritex_core::zlib_compress(&form.content_stream);
    let (resources_dict, group_dict, objects) =
        prepare_embedded_pdf_resources(bytes, form.page_obj_id);
    Some(PreparedPdfXObject {
        bbox_bp: form.bbox_bp,
        packed_content,
        resources_dict,
        group_dict,
        objects,
    })
}

fn prepare_xobject_asset(bytes: &[u8], page_num: u32) -> Option<PreparedXObject> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return decode_png_for_pdf(bytes).ok().map(PreparedXObject::Png);
    }
    let meta = inspect_graphic_bytes(bytes)?;
    match meta.format {
        GraphicFormat::Jpeg => Some(PreparedXObject::Jpeg(meta)),
        GraphicFormat::Png => decode_png_for_pdf(bytes).ok().map(PreparedXObject::Png),
        GraphicFormat::Pdf => prepare_pdf_xobject(bytes, page_num).map(PreparedXObject::Pdf),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn prepare_xobject_assets(assets: &[(String, u32, Arc<[u8]>)]) -> Vec<Option<PreparedXObject>> {
    let avail = std::thread::available_parallelism().map_or(1, |n| n.get());
    let workers = assets.len().min(avail).min(16);
    if workers <= 1 || assets.len() < 2 {
        return assets
            .iter()
            .map(|(_, p, b)| prepare_xobject_asset(b, *p))
            .collect();
    }
    ferritex_core::par_work_steal(
        assets,
        workers,
        ferritex_core::WORKER_STACK_SMALL,
        |(_, p, b)| prepare_xobject_asset(b, *p),
    )
}

#[cfg(target_arch = "wasm32")]
fn prepare_xobject_assets(assets: &[(String, u32, Arc<[u8]>)]) -> Vec<Option<PreparedXObject>> {
    assets
        .iter()
        .map(|(_, p, b)| prepare_xobject_asset(b, *p))
        .collect()
}

type XObjMap = HashMap<String, Vec<(u32, EmbeddedXObjectInfo)>>;

#[inline]
fn lookup_xobj<'a>(map: &'a XObjMap, asset_path: &str, page_num: u32) -> Option<&'a EmbeddedXObjectInfo> {
    let entries = map.get(asset_path)?;
    let pno = page_num.max(1);
    entries
        .iter()
        .find(|(p, _)| *p == pno)
        .or_else(|| entries.first())
        .map(|(_, info)| info)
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
            let base_obj_id = offsets.len();
            offsets.resize(base_obj_id + form.objects.len(), 0);
            let res_dict = if let Some(ref tpl) = form.resources_dict {
                let mut res_bytes = Vec::with_capacity(tpl.bytes.len() + tpl.refs.len() * 10);
                tpl.stamp_into(base_obj_id, &mut res_bytes);
                String::from_utf8(res_bytes).unwrap_or_else(|_| String::from("<< >>"))
            } else {
                String::from("<< >>")
            };
            let group_clause = if let Some(ref gtpl) = form.group_dict {
                let mut grp_bytes = Vec::with_capacity(gtpl.bytes.len() + gtpl.refs.len() * 10);
                gtpl.stamp_into(base_obj_id, &mut grp_bytes);
                match String::from_utf8(grp_bytes) {
                    Ok(s) if !s.trim().is_empty() => format!(" /Group {s}"),
                    _ => String::new(),
                }
            } else {
                String::new()
            };
            for (slot, obj) in form.objects.into_iter().enumerate() {
                let dst_id = base_obj_id + slot;
                offsets[dst_id] = pdf.len();
                let hdr = format!("{dst_id} 0 obj\n");
                pdf.extend_from_slice(hdr.as_bytes());
                match obj {
                    PreparedPdfResObj::Body(tpl) => {
                        tpl.stamp_into(base_obj_id, pdf);
                        pdf.extend_from_slice(b"\nendobj\n");
                    }
                    PreparedPdfResObj::Stream { dict, data } => {
                        dict.stamp_into(base_obj_id, pdf);
                        pdf.extend_from_slice(b"\nstream\n");
                        pdf.extend_from_slice(&data);
                        pdf.extend_from_slice(b"\nendstream\nendobj\n");
                    }
                    PreparedPdfResObj::Null => {
                        pdf.extend_from_slice(b"null\nendobj\n");
                    }
                }
            }
            let obj_id = offsets.len();
            offsets.push(pdf.len());
            let [x0, y0, x1, y1] = form.bbox_bp;
            let hdr = format!(
                "{obj_id} 0 obj\n<< /Type /XObject /Subtype /Form /FormType 1 /BBox [{x0:.3} {y0:.3} {x1:.3} {y1:.3}]{group_clause} /Resources {res_dict} /Filter /FlateDecode /Length {} >>\nstream\n",
                form.packed_content.len()
            );
            pdf.extend_from_slice(hdr.as_bytes());
            pdf.extend_from_slice(&form.packed_content);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");
            EmbeddedXObjectInfo {
                alias,
                obj_id,
                form_bbox_bp: Some(form.bbox_bp),
            }
        }
    }
}

#[derive(Clone)]
enum SrcPdfObj {
    Body(Vec<u8>),
    Stream { dict: Vec<u8>, data: Vec<u8> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PdfTok<'a> {
    DictStart,
    DictEnd,
    ArrStart,
    ArrEnd,
    Name(&'a [u8]),
    Raw(&'a [u8]),
    Atom(&'a [u8]),
}

#[inline]
fn is_pdf_ws(b: u8) -> bool {
    matches!(b, 0x00 | 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

#[inline]
fn is_pdf_delim(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

fn skip_pdf_ws_and_comments(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() {
        let b = bytes[*pos];
        if is_pdf_ws(b) {
            *pos += 1;
        } else if b == b'%' {
            *pos += 1;
            while *pos < bytes.len() && !matches!(bytes[*pos], b'\r' | b'\n') {
                *pos += 1;
            }
        } else {
            break;
        }
    }
}

fn next_pdf_tok<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<PdfTok<'a>> {
    skip_pdf_ws_and_comments(bytes, pos);
    if *pos >= bytes.len() {
        return None;
    }
    let start = *pos;
    match bytes[start] {
        b'<' if bytes.get(start + 1) == Some(&b'<') => {
            *pos += 2;
            Some(PdfTok::DictStart)
        }
        b'>' if bytes.get(start + 1) == Some(&b'>') => {
            *pos += 2;
            Some(PdfTok::DictEnd)
        }
        b'[' => {
            *pos += 1;
            Some(PdfTok::ArrStart)
        }
        b']' => {
            *pos += 1;
            Some(PdfTok::ArrEnd)
        }
        b'(' => {
            *pos += 1;
            let mut depth = 1usize;
            while *pos < bytes.len() && depth > 0 {
                match bytes[*pos] {
                    b'\\' => *pos = (*pos + 2).min(bytes.len()),
                    b'(' => {
                        depth += 1;
                        *pos += 1;
                    }
                    b')' => {
                        depth -= 1;
                        *pos += 1;
                    }
                    _ => *pos += 1,
                }
            }
            Some(PdfTok::Raw(&bytes[start..*pos]))
        }
        b'<' => {
            *pos += 1;
            while *pos < bytes.len() && bytes[*pos] != b'>' {
                *pos += 1;
            }
            if *pos < bytes.len() {
                *pos += 1;
            }
            Some(PdfTok::Raw(&bytes[start..*pos]))
        }
        b'/' => {
            *pos += 1;
            while *pos < bytes.len() && !is_pdf_ws(bytes[*pos]) && !is_pdf_delim(bytes[*pos]) {
                *pos += 1;
            }
            Some(PdfTok::Name(&bytes[start..*pos]))
        }
        b')' | b'>' | b'{' | b'}' => {
            *pos += 1;
            Some(PdfTok::Raw(&bytes[start..*pos]))
        }
        _ => {
            while *pos < bytes.len() && !is_pdf_ws(bytes[*pos]) && !is_pdf_delim(bytes[*pos]) {
                *pos += 1;
            }
            Some(PdfTok::Atom(&bytes[start..*pos]))
        }
    }
}

fn parse_ascii_u32(s: &[u8]) -> Option<u32> {
    if s.is_empty() || s.len() > 10 || !s.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    core::str::from_utf8(s).ok()?.parse::<u32>().ok()
}

fn parse_ascii_u16(s: &[u8]) -> Option<u16> {
    if s.is_empty() || s.len() > 5 || !s.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    core::str::from_utf8(s).ok()?.parse::<u16>().ok()
}

/// Advance `pos` past one complete PDF value (including `<id> <gen> R`, nested `<<...>>`, or `[...]`).
fn skip_pdf_value(bytes: &[u8], pos: &mut usize) -> bool {
    let Some(tok) = next_pdf_tok(bytes, pos) else {
        return false;
    };
    match tok {
        PdfTok::DictStart => {
            let mut depth = 1usize;
            while let Some(t) = next_pdf_tok(bytes, pos) {
                match t {
                    PdfTok::DictStart => depth += 1,
                    PdfTok::DictEnd => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            true
        }
        PdfTok::ArrStart => {
            let mut depth = 1usize;
            while let Some(t) = next_pdf_tok(bytes, pos) {
                match t {
                    PdfTok::ArrStart => depth += 1,
                    PdfTok::ArrEnd => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            true
        }
        PdfTok::Atom(a) if parse_ascii_u32(a).is_some() => {
            let save = *pos;
            if let (Some(PdfTok::Atom(g)), Some(PdfTok::Atom(b"R"))) =
                (next_pdf_tok(bytes, pos), next_pdf_tok(bytes, pos))
            {
                if parse_ascii_u16(g).is_some() {
                    return true;
                }
            }
            *pos = save;
            true
        }
        _ => true,
    }
}

fn extract_pdf_dict_entry<'a>(dict_bytes: &'a [u8], want_key: &[u8]) -> Option<&'a [u8]> {
    let mut pos = 0usize;
    let PdfTok::DictStart = next_pdf_tok(dict_bytes, &mut pos)? else {
        return None;
    };
    loop {
        let tok = next_pdf_tok(dict_bytes, &mut pos)?;
        match tok {
            PdfTok::DictEnd => return None,
            PdfTok::Name(k) => {
                skip_pdf_ws_and_comments(dict_bytes, &mut pos);
                let val_start = pos;
                if !skip_pdf_value(dict_bytes, &mut pos) {
                    return None;
                }
                if k == want_key {
                    return Some(&dict_bytes[val_start..pos]);
                }
            }
            _ => {}
        }
    }
}

fn parse_indirect_ref(val: &[u8]) -> Option<u32> {
    let mut pos = 0usize;
    let PdfTok::Atom(id_s) = next_pdf_tok(val, &mut pos)? else {
        return None;
    };
    let PdfTok::Atom(gen_s) = next_pdf_tok(val, &mut pos)? else {
        return None;
    };
    let PdfTok::Atom(b"R") = next_pdf_tok(val, &mut pos)? else {
        return None;
    };
    if next_pdf_tok(val, &mut pos).is_some() {
        return None;
    }
    let _ = parse_ascii_u16(gen_s)?;
    parse_ascii_u32(id_s)
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let (&first, rest) = needle.split_first()?;
    if haystack.len() < needle.len() {
        return None;
    }
    let end = haystack.len() - needle.len() + 1;
    let mut pos = 0usize;
    while let Some(rel) = haystack[pos..end].iter().position(|&b| b == first) {
        let idx = pos + rel;
        if &haystack[idx + 1..idx + needle.len()] == rest {
            return Some(idx);
        }
        pos = idx + 1;
    }
    None
}

fn trim_pdf_slice(mut s: &[u8]) -> &[u8] {
    while let Some(&b) = s.first() {
        if is_pdf_ws(b) {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&b) = s.last() {
        if is_pdf_ws(b) {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    s
}

fn index_embedded_pdf_objects(bytes: &[u8]) -> HashMap<u32, SrcPdfObj> {
    let mut objs: HashMap<u32, SrcPdfObj> = HashMap::new();
    let mut obj_streams: Vec<(u32, Vec<u8>, Vec<u8>)> = Vec::new();
    let mut indirect_len_streams: Vec<(u32, Vec<u8>, usize, u32)> = Vec::new();
    let mut pos = 0usize;
    let mut prev2: Option<&[u8]> = None;
    let mut prev1: Option<&[u8]> = None;

    while let Some(tok) = next_pdf_tok(bytes, &mut pos) {
        if tok == PdfTok::Atom(b"obj") {
            if let (Some(id_s), Some(gen_s)) = (prev2, prev1) {
                if let (Some(id), Some(_)) = (parse_ascii_u32(id_s), parse_ascii_u16(gen_s)) {
                    skip_pdf_ws_and_comments(bytes, &mut pos);
                    let body_start = pos;
                    if skip_pdf_value(bytes, &mut pos) {
                        let val_end = pos;
                        let after_val = pos;
                        match next_pdf_tok(bytes, &mut pos) {
                            Some(PdfTok::Atom(b"stream")) => {
                                let dict = trim_pdf_slice(&bytes[body_start..val_end]).to_vec();
                                let mut s_start = pos;
                                if bytes.get(s_start) == Some(&b'\r') && bytes.get(s_start + 1) == Some(&b'\n') {
                                    s_start += 2;
                                } else if matches!(bytes.get(s_start), Some(b'\n' | b'\r')) {
                                    s_start += 1;
                                }
                                let len_entry = extract_pdf_dict_entry(&dict, b"/Length").map(trim_pdf_slice);
                                let direct_len = len_entry
                                    .and_then(parse_ascii_u32)
                                    .map(|n| n as usize);
                                let indirect_len_id = if direct_len.is_none() {
                                    len_entry.and_then(parse_indirect_ref)
                                } else {
                                    None
                                };
                                let (s_end, next_pos) = if let Some(len) = direct_len.filter(|&l| {
                                    s_start.checked_add(l).is_some_and(| end| {
                                        end <= bytes.len() && {
                                            let mut p = end;
                                            skip_pdf_ws_and_comments(bytes, &mut p);
                                            bytes[p..].starts_with(b"endstream")
                                        }
                                    })
                                }) {
                                    let end = s_start + len;
                                    let mut p = end;
                                    skip_pdf_ws_and_comments(bytes, &mut p);
                                    (end, (p + 9).min(bytes.len()))
                                } else if let Some(rel) = find_bytes(&bytes[s_start..], b"endstream") {
                                    let mut end = s_start + rel;
                                    if end >= s_start + 2 && &bytes[end - 2..end] == b"\r\n" {
                                        end -= 2;
                                    } else if end > s_start && matches!(bytes[end - 1], b'\n' | b'\r') {
                                        end -= 1;
                                    }
                                    (end, (s_start + rel + 9).min(bytes.len()))
                                } else {
                                    (s_start, bytes.len())
                                };
                                let data = bytes[s_start..s_end].to_vec();
                                pos = next_pos;
                                let save_end = pos;
                                if next_pdf_tok(bytes, &mut pos) != Some(PdfTok::Atom(b"endobj")) {
                                    pos = save_end;
                                }
                                if let Some(len_oid) = indirect_len_id {
                                    indirect_len_streams.push((id, dict.clone(), s_start, len_oid));
                                }
                                if extract_pdf_dict_entry(&dict, b"/Type")
                                    .map(trim_pdf_slice)
                                    == Some(b"/ObjStm")
                                {
                                    obj_streams.push((id, dict.clone(), data.clone()));
                                }
                                objs.insert(id, SrcPdfObj::Stream { dict, data });
                                prev2 = None;
                                prev1 = None;
                                continue;
                            }
                            Some(PdfTok::Atom(b"endobj")) => {
                                let body = trim_pdf_slice(&bytes[body_start..val_end]).to_vec();
                                objs.insert(id, SrcPdfObj::Body(body));
                                prev2 = None;
                                prev1 = None;
                                continue;
                            }
                            _ => {
                                pos = after_val;
                                let body = trim_pdf_slice(&bytes[body_start..val_end]).to_vec();
                                objs.insert(id, SrcPdfObj::Body(body));
                            }
                        }
                    }
                }
            }
        }
        prev2 = prev1;
        prev1 = match tok {
            PdfTok::Atom(a) => Some(a),
            _ => None,
        };
    }

    for (sid, dict, s_start, len_oid) in indirect_len_streams {
        let Some(SrcPdfObj::Body(len_body)) = objs.get(&len_oid) else {
            continue;
        };
        let Some(len) = parse_ascii_u32(trim_pdf_slice(len_body)).map(|n| n as usize) else {
            continue;
        };
        let Some(end) = s_start.checked_add(len).filter(|&end| {
            end <= bytes.len() && {
                let mut p = end;
                skip_pdf_ws_and_comments(bytes, &mut p);
                bytes[p..].starts_with(b"endstream")
            }
        }) else {
            continue;
        };
        let exact_data = bytes[s_start..end].to_vec();
        objs.insert(
            sid,
            SrcPdfObj::Stream {
                dict,
                data: exact_data.clone(),
            },
        );
        for (os_id, _, os_data) in &mut obj_streams {
            if *os_id == sid {
                *os_data = exact_data.clone();
            }
        }
    }

    // Also unpack PDF 1.5 `/Type /ObjStm` compressed object streams so matplotlib / Cairo / pdfTeX
    // PDF figures with compressed font descriptors or resources embed cleanly.
    for (_, dict, raw) in obj_streams {
        let Some(n_objs) = extract_pdf_dict_entry(&dict, b"/N")
            .and_then(|v| parse_ascii_u32(trim_pdf_slice(v)))
            .map(|n| n as usize)
        else {
            continue;
        };
        let Some(first_off) = extract_pdf_dict_entry(&dict, b"/First")
            .and_then(|v| parse_ascii_u32(trim_pdf_slice(v)))
            .map(|n| n as usize)
        else {
            continue;
        };
        let is_flate = extract_pdf_dict_entry(&dict, b"/Filter")
            .is_some_and(|f| find_bytes(f, b"/FlateDecode").is_some());
        let decoded_buf;
        let unpacked: &[u8] = if is_flate {
            let Ok(dec) = ferritex_core::zlib::zlib_decompress_limited(&raw, 16 << 20) else {
                continue;
            };
            decoded_buf = dec;
            &decoded_buf
        } else {
            &raw
        };
        if first_off > unpacked.len() || n_objs > 8192 {
            continue;
        }
        let mut hpos = 0usize;
        let mut pairs: Vec<(u32, usize)> = Vec::with_capacity(n_objs.min(256));
        for _ in 0..n_objs {
            let Some(PdfTok::Atom(id_s)) = next_pdf_tok(&unpacked[..first_off], &mut hpos) else {
                break;
            };
            let Some(PdfTok::Atom(off_s)) = next_pdf_tok(&unpacked[..first_off], &mut hpos) else {
                break;
            };
            let (Some(oid), Some(rel)) = (parse_ascii_u32(id_s), parse_ascii_u32(off_s)) else {
                break;
            };
            let Some(abs) = first_off.checked_add(rel as usize).filter(|&a| a <= unpacked.len()) else {
                break;
            };
            pairs.push((oid, abs));
        }
        for (i, &(oid, start)) in pairs.iter().enumerate() {
            if objs.contains_key(&oid) {
                continue;
            }
            let end = pairs.get(i + 1).map_or(unpacked.len(), |&(_, next_s)| next_s.max(start));
            let slice = trim_pdf_slice(&unpacked[start..end]);
            if !slice.is_empty() {
                objs.insert(oid, SrcPdfObj::Body(slice.to_vec()));
            }
        }
    }

    objs
}

fn compile_pdf_template(
    slice: &[u8],
    override_stream_len: Option<usize>,
    remap: &mut HashMap<u32, usize>,
    queue: &mut Vec<u32>,
) -> PdfTemplate {
    let mut out = Vec::with_capacity(slice.len() + 16);
    let mut refs: Vec<(usize, usize)> = Vec::new();
    let mut pos = 0usize;
    let push_sep = |out: &mut Vec<u8>, next_first: u8| {
        if let Some(&last) = out.last() {
            if !is_pdf_ws(last)
                && !matches!(last, b'[' | b'>' | b')')
                && !is_pdf_delim(next_first)
            {
                out.push(b' ');
            } else if last == b'>' && next_first == b'>' {
                out.push(b' ');
            } else if last == b'<' && next_first == b'<' {
                out.push(b' ');
            }
        }
    };

    while let Some(tok) = next_pdf_tok(slice, &mut pos) {
        match tok {
            PdfTok::DictStart => {
                if out.last().is_some_and(|&b| !is_pdf_ws(b)) {
                    out.push(b' ');
                }
                out.extend_from_slice(b"<< ");
            }
            PdfTok::DictEnd => {
                if out.last().is_some_and(|&b| !is_pdf_ws(b)) {
                    out.push(b' ');
                }
                out.extend_from_slice(b">>");
            }
            PdfTok::ArrStart => {
                if out.last().is_some_and(|&b| !is_pdf_ws(b) && b != b'[') {
                    out.push(b' ');
                }
                out.push(b'[');
            }
            PdfTok::ArrEnd => {
                out.push(b']');
            }
            PdfTok::Name(b"/Length") if override_stream_len.is_some() => {
                let len = override_stream_len.unwrap();
                let _ = skip_pdf_value(slice, &mut pos);
                if out.last().is_some_and(|&b| !is_pdf_ws(b)) {
                    out.push(b' ');
                }
                let s = format!("/Length {len}");
                out.extend_from_slice(s.as_bytes());
            }
            PdfTok::Name(b"/Parent") => {
                let save = pos;
                if let (Some(PdfTok::Atom(id_s)), Some(PdfTok::Atom(g_s)), Some(PdfTok::Atom(b"R"))) = (
                    next_pdf_tok(slice, &mut pos),
                    next_pdf_tok(slice, &mut pos),
                    next_pdf_tok(slice, &mut pos),
                ) {
                    if parse_ascii_u32(id_s).is_some() && parse_ascii_u16(g_s).is_some() {
                        // Drop `/Parent <id> <gen> R` back-pointers into the source page tree.
                        continue;
                    }
                }
                pos = save;
                if out.last().is_some_and(|&b| !is_pdf_ws(b)) {
                    out.push(b' ');
                }
                out.extend_from_slice(b"/Parent");
            }
            PdfTok::Name(n) => {
                if out.last().is_some_and(|&b| !is_pdf_ws(b) && b != b'[') {
                    out.push(b' ');
                }
                out.extend_from_slice(n);
            }
            PdfTok::Raw(r) => {
                if out.last().is_some_and(|&b| !is_pdf_ws(b) && b != b'[') {
                    out.push(b' ');
                }
                out.extend_from_slice(r);
            }
            PdfTok::Atom(a) => {
                if let Some(src_id) = parse_ascii_u32(a) {
                    let save = pos;
                    if let (Some(PdfTok::Atom(g_s)), Some(PdfTok::Atom(b"R"))) =
                        (next_pdf_tok(slice, &mut pos), next_pdf_tok(slice, &mut pos))
                    {
                        if parse_ascii_u16(g_s).is_some() {
                            let rel_slot = if let Some(&existing) = remap.get(&src_id) {
                                Some(existing)
                            } else if remap.len() < 4096 {
                                let slot = remap.len();
                                remap.insert(src_id, slot);
                                queue.push(src_id);
                                Some(slot)
                            } else {
                                None
                            };
                            push_sep(&mut out, b'0');
                            if let Some(slot) = rel_slot {
                                refs.push((out.len(), slot));
                                // Placeholder 'R' so subsequent token spacing matches `<id> 0 R` byte-for-byte.
                                out.push(b'R');
                            } else {
                                out.extend_from_slice(b"null");
                            }
                            continue;
                        }
                    }
                    pos = save;
                }
                push_sep(&mut out, a[0]);
                out.extend_from_slice(a);
            }
        }
    }
    PdfTemplate { bytes: out, refs }
}

/// Pre-parse and template the target page's `/Resources` and `/Group` dictionaries (and all
/// transitively referenced font, encoding, ToUnicode, ExtGState, ColorSpace, Pattern, Shading,
/// and nested XObject objects) from an embedded `.pdf` graphic on a worker thread, using relative
/// object slots `0..K` that are stamped with `base_obj_id + slot` during sequential PDF assembly.
fn prepare_embedded_pdf_resources(
    src_bytes: &[u8],
    target_page_id: Option<u32>,
) -> (Option<PdfTemplate>, Option<PdfTemplate>, Vec<PreparedPdfResObj>) {
    let objs = index_embedded_pdf_objects(src_bytes);
    if objs.is_empty() {
        return (None, None, Vec::new());
    }

    let page_id = target_page_id.filter(|id| objs.contains_key(id)).or_else(|| {
        let mut ids: Vec<u32> = objs.keys().copied().collect();
        ids.sort_unstable();
        ids.into_iter().find(|id| {
            matches!(
                objs.get(id),
                Some(SrcPdfObj::Body(b))
                    if extract_pdf_dict_entry(b, b"/Type").map(trim_pdf_slice) == Some(b"/Page")
            )
        })
    });

    // Extract `/Group` from the `/Page` dictionary if present (transparency blending color space).
    let raw_group: Option<Vec<u8>> = page_id.and_then(|pid| {
        let SrcPdfObj::Body(dict) = objs.get(&pid)? else {
            return None;
        };
        let grp = trim_pdf_slice(extract_pdf_dict_entry(dict, b"/Group")?);
        if grp.is_empty() {
            None
        } else {
            Some(grp.to_vec())
        }
    });

    // Walk from the page up `/Parent` (up to 8 hops) to find `/Resources`.
    let mut cur_id = page_id;
    let mut raw_res: Option<Vec<u8>> = None;
    for _ in 0..8 {
        let Some(cid) = cur_id else { break };
        let Some(SrcPdfObj::Body(dict)) = objs.get(&cid) else {
            break;
        };
        if let Some(res_entry) = extract_pdf_dict_entry(dict, b"/Resources") {
            let trimmed = trim_pdf_slice(res_entry);
            if let Some(rid) = parse_indirect_ref(trimmed) {
                if let Some(SrcPdfObj::Body(rdict)) = objs.get(&rid) {
                    raw_res = Some(rdict.clone());
                } else {
                    raw_res = Some(trimmed.to_vec());
                }
            } else {
                raw_res = Some(trimmed.to_vec());
            }
            break;
        }
        cur_id = extract_pdf_dict_entry(dict, b"/Parent")
            .map(trim_pdf_slice)
            .and_then(parse_indirect_ref);
    }

    if raw_res.is_none() && raw_group.is_none() {
        return (None, None, Vec::new());
    }

    let mut remap: HashMap<u32, usize> = HashMap::new();
    let mut queue: Vec<u32> = Vec::new();
    let res_tpl = raw_res
        .as_deref()
        .map(|rb| compile_pdf_template(rb, None, &mut remap, &mut queue));
    let grp_tpl = raw_group
        .as_deref()
        .map(|gb| compile_pdf_template(gb, None, &mut remap, &mut queue));

    let mut prepared_objs = Vec::with_capacity(queue.len());
    let mut q_idx = 0usize;
    while q_idx < queue.len() {
        let src_id = queue[q_idx];
        q_idx += 1;
        match objs.get(&src_id) {
            Some(SrcPdfObj::Body(body)) => {
                let tpl = compile_pdf_template(body, None, &mut remap, &mut queue);
                prepared_objs.push(PreparedPdfResObj::Body(tpl));
            }
            Some(SrcPdfObj::Stream { dict, data }) => {
                let tpl = compile_pdf_template(dict, Some(data.len()), &mut remap, &mut queue);
                prepared_objs.push(PreparedPdfResObj::Stream {
                    dict: tpl,
                    data: data.clone(),
                });
            }
            None => {
                prepared_objs.push(PreparedPdfResObj::Null);
            }
        }
    }

    (res_tpl, grp_tpl, prepared_objs)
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
    xobj_map: &XObjMap,
) -> Vec<u8> {
    build_page_content_stream_with(page, page_w_bp, page_h_bp, used_fonts, xobj_map, |s, u, f, t, x, y| {
        pf.emit_run(s, u, f, t, x, y);
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn build_page_content_stream_readonly(
    page: &ShippedPage,
    page_w_bp: f64,
    page_h_bp: f64,
    pf: &pdffonts::PdfFonts,
    used_fonts: &mut BTreeSet<usize>,
    xobj_map: &XObjMap,
) -> Vec<u8> {
    build_page_content_stream_with(page, page_w_bp, page_h_bp, used_fonts, xobj_map, |s, u, f, t, x, y| {
        pf.emit_run_readonly(s, u, f, t, x, y);
    })
}

fn build_page_content_stream_with<F>(
    page: &ShippedPage,
    page_w_bp: f64,
    page_h_bp: f64,
    used_fonts: &mut BTreeSet<usize>,
    xobj_map: &XObjMap,
    mut emit_glyph_run: F,
) -> Vec<u8>
where
    F: FnMut(&mut String, &mut BTreeSet<usize>, FontKey, &str, f64, f64),
{
    let mut s = String::with_capacity(page.elements.len() * 64 + 128);
    if let Some(bg) = page.page_bg_rgba {
        s.push_str("q\n");
        push_pdf_rgb(&mut s, bg);
        let _ = writeln!(s, "0 0 {page_w_bp:.3} {page_h_bp:.3} re f\nQ");
    }
    let mut cur_color = 0x0000_00ffu32;
    s.push_str("0 g 0 G\n");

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
                emit_glyph_run(&mut s, used_fonts, *font, text, x_bp, y_bp);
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
                let h_bp = height.to_bp_f64().max(0.15);
                let y_bp = page_h_bp - top_y.to_bp_f64() - h_bp;
                let w_bp = width.to_bp_f64().max(0.15);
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
                page_num,
                crop,
                ..
            } => {
                let x_bp = x.to_bp_f64();
                let w_bp = width.to_bp_f64().max(0.1);
                let h_bp = height.to_bp_f64().max(0.1);
                let bottom_y_bp = page_h_bp - top_y.to_bp_f64() - h_bp;

                if let Some(info) = lookup_xobj(xobj_map, asset_path, *page_num) {
                    s.push_str("q ");
                    if crop.is_some_and(|c| c.clip) {
                        let _ = write!(s, "{x_bp:.3} {bottom_y_bp:.3} {w_bp:.3} {h_bp:.3} re W n ");
                    }
                    if let Some([bx0, by0, bx1, by1]) = info.form_bbox_bp {
                        let (crop_x0, crop_y0, crop_bw, crop_bh) = if let Some(c) = crop {
                            (
                                bx0 + c.llx.to_bp_f64(),
                                by0 + c.lly.to_bp_f64(),
                                (c.urx - c.llx).to_bp_f64().abs().max(0.1),
                                (c.ury - c.lly).to_bp_f64().abs().max(0.1),
                            )
                        } else {
                            (
                                bx0,
                                by0,
                                (bx1 - bx0).abs().max(0.1),
                                (by1 - by0).abs().max(0.1),
                            )
                        };
                        let sx = w_bp / crop_bw;
                        let sy = h_bp / crop_bh;
                        let tx = x_bp - crop_x0 * sx;
                        let ty = bottom_y_bp - crop_y0 * sy;
                        // Reset to PDF 1.7 `/Page` initial graphics state (`DeviceGray` black) before
                        // invoking the Form XObject so Quartz/Cairo `sc`/`SC` commands see 1-arg gray
                        // rather than an outer `rg`/`RG` color space.
                        let _ = writeln!(
                            s,
                            "0 g 0 G 1 w 0 J 0 j 10 M [] 0 d {sx:.5} 0 0 {sy:.5} {tx:.3} {ty:.3} cm /{} Do Q",
                            info.alias
                        );
                    } else if let Some(c) = crop {
                        let nw = c.nat_w.sp().max(1) as f64;
                        let nh = c.nat_h.sp().max(1) as f64;
                        let u0 = c.llx.sp() as f64 / nw;
                        let v0 = c.lly.sp() as f64 / nh;
                        let du = ((c.urx - c.llx).sp().abs() as f64 / nw).max(1e-4);
                        let dv = ((c.ury - c.lly).sp().abs() as f64 / nh).max(1e-4);
                        let sx = w_bp / du;
                        let sy = h_bp / dv;
                        let tx = x_bp - u0 * sx;
                        let ty = bottom_y_bp - v0 * sy;
                        let _ = writeln!(
                            s,
                            "{sx:.5} 0 0 {sy:.5} {tx:.3} {ty:.3} cm /{} Do Q",
                            info.alias
                        );
                    } else {
                        let _ = writeln!(
                            s,
                            "{w_bp:.3} 0 0 {h_bp:.3} {x_bp:.3} {bottom_y_bp:.3} cm /{} Do Q",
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
            LayoutElement::LinkAnnotation { .. }
            | LayoutElement::Destination { .. }
            | LayoutElement::Write { .. } => {}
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
    if (rgba & 0xffff_ff00) == 0 {
        out.push_str("0 g 0 G\n");
        return;
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use ferritex_core::{Scaled, SourceSpan};
    use ferritex_layout::{LayoutElement, ShippedPage};
    use ferritex_vfs::MemoryVfs;

    #[test]
    fn clones_embedded_pdf_form_resources_and_remaps_indirect_refs() {
        let fig_pdf = b"%PDF-1.4\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 /Resources << /Font << /F1 4 0 R >> >> >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Contents 5 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Parent 2 0 R >>\nendobj\n\
5 0 obj\n<< /Length 31 >>\nstream\nBT /F1 10 Tf 10 20 Td (Axis) Tj ET\nendstream\nendobj\n\
trailer\n<< /Root 1 0 R >>\n%%EOF\n";

        let vfs = MemoryVfs::new();
        vfs.insert_file("plot.pdf", fig_pdf.to_vec());

        let page = ShippedPage {
            page_number: 1,
            display_number: 1,
            page_width: Scaled::from_pt_int(612),
            page_height: Scaled::from_pt_int(792),
            page_bg_rgba: None,
            elements: vec![LayoutElement::Image {
                asset_path: "plot.pdf".to_string(),
                page_num: 1,
                angle_milli_deg: 0,
                crop: None,
                x: Scaled::from_pt_int(72),
                top_y: Scaled::from_pt_int(72),
                width: Scaled::from_pt_int(100),
                height: Scaled::from_pt_int(50),
                span: SourceSpan::default(),
            }],
            outlines: Vec::new(),
            content_hash: 1,
        };

        let (out_pdf, warnings) = write_pdf_report(&[page], None, Some(&vfs));
        assert!(warnings.is_empty(), "unexpected PDF warnings: {warnings:?}");
        let txt = String::from_utf8_lossy(&out_pdf);
        assert!(
            txt.contains("/Subtype /Form"),
            "embedded PDF must be emitted as a Form XObject"
        );
        assert!(
            txt.contains("/Font << /F1 "),
            "inherited /Resources /Font dictionary must be cloned onto Form XObject: {txt}"
        );
        assert!(
            txt.contains("/BaseFont /Helvetica"),
            "indirect /Font child object 4 0 R must be cloned and remapped into output PDF: {txt}"
        );
        // Verify /Parent back-pointer inside cloned object 4 was stripped so it never points into outer page tree.
        assert!(
            !txt.contains("/BaseFont /Helvetica /Parent"),
            "/Parent back-pointer must be stripped from cloned embedded resources: {txt}"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn parallel_pdf_writer_and_parallel_pass2_match_serial_pdf_byte_for_byte() {
        use ferritex_layout::IncrementalEngine;
        use ferritex_vfs::native::NativeVfs;

        let vfs = NativeVfs::new(".");
        let mut doc = String::with_capacity(380_000);
        doc.push_str(
            r#"\documentclass[10pt]{article}
\usepackage{amsmath,amsthm,hyperref,cleveref}
\newtheorem{theorem}{Theorem}[section]
\title{Bit-Exact Multi-Core PDF & Pass-2 Verification}
\author{Evelyn Vance \and Łódź \& Erdős}
\date{December 2026}
\begin{document}
\maketitle
"#,
        );
        for sec in 1..=360 {
            let fwd = ((sec * 7 + 19) % 360) + 1;
            let bwd = if sec > 2 { sec - 2 } else { 360 };
            doc.push_str(&format!(
                "\\section{{Section {sec}: Spectral Bounds}}\\label{{sec:s{sec}}}\n\
In Section~\\ref{{sec:s{fwd}}} (page~\\pageref{{sec:s{bwd}}}), we verify ligatures \
office, affine, difficult, accents Erd\\H{{o}}s, \\L\\'od\\'z, and math \
$\\sum_{{k=1}}^{{{sec}}} \\frac{{\\alpha_k^2}}{{1 + \\beta_k}} \\leq \\sqrt{{{sec}}}$ \
with \\Cref{{eq:e{fwd}}} and \\cite{{knuth84,plass81}}.\n\n\
\\begin{{equation}}\\label{{eq:e{sec}}}\n\
\\mathcal{{F}}_{{{sec}}}(x) = \\int_0^1 x^{{{sec}}} \\, dx\n\
\\end{{equation}}\n\n\
Paragraph two of section {sec} adds enough running prose to span over 160 shipped pages \
while exercising Computer Modern optical sizes, math italic/symbol/extension Type~1 subsets, \
ToUnicode CMaps, internal hyperref Link annotations, and PDF Outlines across multiple columns \
of numerical estimates and operator resolvent bounds.\n\n\
Paragraph three of section {sec} continues with bounded operators on Hilbert spaces, \
resolvent estimates, Sobolev embeddings, spectral projections, and exact scaled-point arithmetic \
across shard boundaries so that every worker thread exercises multi-font glyph placement.\n\n\
Paragraph four of section {sec} concludes the local convergence proof by verifying uniform \
stability of the discretized variational functional under arbitrary mesh refinements.\n\n"
            ));
        }
        doc.push_str(
            r#"\begin{thebibliography}{9}
\bibitem{knuth84} D. E. Knuth, \textit{The TeXbook}, 1984.
\bibitem{plass81} M. F. Plass and D. E. Knuth, Breaking paragraphs into lines, 1981.
\end{thebibliography}
\end{document}
"#,
        );

        let mut par_eng = IncrementalEngine::new(&vfs);
        par_eng.compile_cold_with_parallel(doc.as_bytes(), &vfs, true);

        let mut ser_eng = IncrementalEngine::new(&vfs);
        ser_eng.compile_cold_serial(doc.as_bytes(), &vfs);

        assert!(
            par_eng.pages().len() >= 160,
            "expected >= 160 pages, got {}",
            par_eng.pages().len()
        );
        assert_eq!(par_eng.pages(), ser_eng.pages());

        let mut pf_par = pdffonts::PdfFonts::new(Some(&par_eng.fonts), Some(&vfs));
        let pdf_par = write_pdf_inner_mode(par_eng.pages(), &mut pf_par, Some(&vfs), true);

        let mut pf_ser = pdffonts::PdfFonts::new(Some(&ser_eng.fonts), Some(&vfs));
        let pdf_ser = write_pdf_inner_mode(ser_eng.pages(), &mut pf_ser, Some(&vfs), false);

        assert_eq!(pf_par.missing, pf_ser.missing);
        assert_eq!(
            pdf_par.len(),
            pdf_ser.len(),
            "PDF byte length diverged between parallel and serial!"
        );
        assert_eq!(
            pdf_par, pdf_ser,
            "PDF bytes (and SHA-256) diverged between parallel and serial!"
        );
    }

    #[test]
    fn form_xobject_resets_devicegray_for_sc_and_preserves_colorspace_group_and_crop() {
        use ferritex_core::ImageCrop;

        // Quartz-style vector PDF figure:
        //  - `/Page` starts with `1 sc 0 0 100 50 re f` (relying on PDF's `DeviceGray` 1-arg page default!)
        //  - `/Resources` defines `/ColorSpace << /Cs1 7 0 R >>` (`[/DeviceRGB]`)
        //  - `/Page` carries `/Group << /Type /Group /S /Transparency /CS 8 0 R >>`
        let quartz_stream = b"q 1 sc 0 0 100 50 re f /Cs1 cs 0.2 0.4 0.8 sc 10 10 30 20 re f Q\n";
        let fig_pdf = format!(
            "%PDF-1.4\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 50] /Group << /Type /Group /S /Transparency /CS 8 0 R >> /Resources 6 0 R /Contents 5 0 R >>\nendobj\n\
5 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n\
6 0 obj\n<< /ProcSet [/PDF] /ColorSpace << /Cs1 7 0 R >> >>\nendobj\n\
7 0 obj\n/DeviceRGB\nendobj\n\
8 0 obj\n/DeviceRGB\nendobj\n\
trailer\n<< /Root 1 0 R >>\n%%EOF\n",
            quartz_stream.len(),
            core::str::from_utf8(quartz_stream).unwrap(),
        );

        let vfs = MemoryVfs::new();
        vfs.insert_file("quartz.pdf", fig_pdf.into_bytes());

        // Natural size of `100 x 50 bp` in TeX `pt`:
        let nat_w = Scaled::from_pt_f64(100.0 * 72.27 / 72.0);
        let nat_h = Scaled::from_pt_f64(50.0 * 72.27 / 72.0);
        // Crop to `[10bp, 5bp, 90bp, 45bp]` (`80 x 40 bp`), scaled 2x to `160 x 80 bp` with `clip=true`.
        let llx = Scaled::from_pt_f64(10.0 * 72.27 / 72.0);
        let lly = Scaled::from_pt_f64(5.0 * 72.27 / 72.0);
        let urx = Scaled::from_pt_f64(90.0 * 72.27 / 72.0);
        let ury = Scaled::from_pt_f64(45.0 * 72.27 / 72.0);
        let box_w = Scaled::from_pt_f64(160.0 * 72.27 / 72.0);
        let box_h = Scaled::from_pt_f64(80.0 * 72.27 / 72.0);

        let page = ShippedPage {
            page_number: 1,
            display_number: 1,
            page_width: Scaled::from_pt_f64(300.0 * 72.27 / 72.0),
            page_height: Scaled::from_pt_f64(200.0 * 72.27 / 72.0),
            page_bg_rgba: None,
            elements: vec![
                // Preceding red RGB rule sets outer page graphics state to `/DeviceRGB` (`1.000 0.000 0.000 rg`)!
                LayoutElement::Rule {
                    x: Scaled::from_pt_int(10),
                    top_y: Scaled::from_pt_int(10),
                    width: Scaled::from_pt_int(20),
                    height: Scaled::from_pt_int(4),
                    color_rgba: 0xff00_00ff,
                    span: SourceSpan::default(),
                },
                LayoutElement::Image {
                    asset_path: "quartz.pdf".to_string(),
                    page_num: 1,
                    angle_milli_deg: 0,
                    crop: Some(ImageCrop {
                        llx,
                        lly,
                        urx,
                        ury,
                        nat_w,
                        nat_h,
                        clip: true,
                    }),
                    x: Scaled::from_pt_f64(40.0 * 72.27 / 72.0),
                    top_y: Scaled::from_pt_f64(30.0 * 72.27 / 72.0),
                    width: box_w,
                    height: box_h,
                    span: SourceSpan::default(),
                },
            ],
            outlines: Vec::new(),
            content_hash: 1,
        };

        let (out_pdf, warnings) = write_pdf_report(&[page], None, Some(&vfs));
        assert!(warnings.is_empty(), "warnings: {warnings:?}");
        let txt = String::from_utf8_lossy(&out_pdf);
        assert!(txt.contains("/BBox [0.000 0.000 100.000 50.000]"), "Form BBox: {txt}");
        assert!(txt.contains("/Group << /Type /Group /S /Transparency /CS "), "Form Group: {txt}");
        assert!(txt.contains("/ColorSpace << /Cs1 "), "Form ColorSpace: {txt}");

        // Inspect uncompressed page stream directly to verify `re W n` clip, `0 g 0 G` reset, and `cm` shift.
        let mut pf = pdffonts::PdfFonts::new(None, Some(&vfs));
        let mut used = BTreeSet::new();
        let mut xmap: XObjMap = HashMap::new();
        xmap.insert(
            "quartz.pdf".to_string(),
            vec![(
                1,
                EmbeddedXObjectInfo {
                    alias: "Im1".to_string(),
                    obj_id: 5,
                    form_bbox_bp: Some([0.0, 0.0, 100.0, 50.0]),
                },
            )],
        );
        let raw_stream = String::from_utf8(build_page_content_stream(
            &ShippedPage {
                page_number: 1,
                display_number: 1,
                page_width: Scaled::from_pt_f64(300.0 * 72.27 / 72.0),
                page_height: Scaled::from_pt_f64(200.0 * 72.27 / 72.0),
                page_bg_rgba: None,
                elements: vec![LayoutElement::Image {
                    asset_path: "quartz.pdf".to_string(),
                    page_num: 1,
                    angle_milli_deg: 0,
                    crop: Some(ImageCrop {
                        llx,
                        lly,
                        urx,
                        ury,
                        nat_w,
                        nat_h,
                        clip: true,
                    }),
                    x: Scaled::from_pt_f64(40.0 * 72.27 / 72.0),
                    top_y: Scaled::from_pt_f64(30.0 * 72.27 / 72.0),
                    width: box_w,
                    height: box_h,
                    span: SourceSpan::default(),
                }],
                outlines: Vec::new(),
                content_hash: 2,
            },
            300.0,
            200.0,
            &mut pf,
            &mut used,
            &xmap,
        ))
        .unwrap();
        // Placed rect is x=40, bottom_y = 200 - 30 - 80 = 90, w=160, h=80;
        // sx = 160/80 = 2.0, sy = 80/40 = 2.0, tx = 40 - 10*2 = 20, ty = 90 - 5*2 = 80.
        assert!(
            raw_stream.contains("40.000 90.000 160.000 80.000 re W n 0 g 0 G 1 w 0 J 0 j 10 M [] 0 d 2.00000 0 0 2.00000 20.000 80.000 cm /Im1 Do Q"),
            "unexpected cropped Form stream: {raw_stream}"
        );

        // Verify Poppler (`pdftoppm`) renders with ZERO `sc`/`SC` stderr warnings and white background!
        #[cfg(not(target_arch = "wasm32"))]
        {
            let tmp_pdf = std::env::temp_dir().join(format!(
                "ftx_quartz_sc_test_{}.pdf",
                std::process::id()
            ));
            if std::fs::write(&tmp_pdf, &out_pdf).is_ok() {
                if let Ok(out) = std::process::Command::new("pdftoppm")
                    .args(["-r", "72", "-f", "1", "-l", "1"])
                    .arg(&tmp_pdf)
                    .output()
                {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    assert!(
                        out.status.success() && stderr.trim().is_empty(),
                        "Poppler emitted errors on Form XObject: {stderr}"
                    );
                    // Verify center of background in cropped Form XObject is white, not solid black!
                    let mut hdr_nl = 0usize;
                    let mut pix_start = 0usize;
                    for (i, &b) in out.stdout.iter().enumerate() {
                        if b == b'\n' {
                            hdr_nl += 1;
                            if hdr_nl == 3 {
                                pix_start = i + 1;
                                break;
                            }
                        }
                    }
                    let px = &out.stdout[pix_start..];
                    // At 72 DPI (`1 px = 1 bp`), `(x=150, top_y=50)` is inside the `1 sc` white region of `quartz.pdf`!
                    let idx = (50 * 300 + 150) * 3;
                    if idx + 3 <= px.len() {
                        assert_eq!(
                            &px[idx..idx + 3],
                            &[255, 255, 255],
                            "expected crisp white background fill from `1 sc`, got {:?}",
                            &px[idx..idx + 3]
                        );
                    }
                }
                let _ = std::fs::remove_file(&tmp_pdf);
            }
        }
    }

    #[test]
    fn guillemets_and_subroutinized_type1_glyphs_emit_zero_missing_glyph_warnings() {
        let src = r#"\documentclass{article}
\begin{document}
Roman «bonjour» and \guillemotleft salut\guillemotright{} and \textit{italic «citation»}.
\end{document}
"#
        .as_bytes();
        // 1. MemoryVfs (no external Type 1 files)
        let mem_vfs = ferritex_vfs::MemoryVfs::new();
        let mut mem_eng = ferritex_layout::IncrementalEngine::new(&mem_vfs);
        mem_eng.compile_cold(src, &mem_vfs);
        let (mem_pdf, mem_warns) =
            write_pdf_report(mem_eng.pages(), Some(&mem_eng.fonts), Some(&mem_vfs));
        assert!(mem_pdf.starts_with(b"%PDF-1.7"));
        assert!(mem_warns.is_empty(), "MemoryVfs warnings: {mem_warns:?}");

        // 2. NativeVfs (TeX Live `cmr10` + `cmti10` -> `ecrm1000`/`ecti1000` + `acmart` Biolinum `/F`)
        #[cfg(not(target_arch = "wasm32"))]
        {
            let nat_vfs = ferritex_vfs::native::NativeVfs::new(".");
            if nat_vfs.read_tfm("cmr10").is_some() {
                let mut nat_eng = ferritex_layout::IncrementalEngine::new(&nat_vfs);
                nat_eng.compile_cold(src, &nat_vfs);
                let (nat_pdf, nat_warns) =
                    write_pdf_report(nat_eng.pages(), Some(&nat_eng.fonts), Some(&nat_vfs));
                assert!(nat_pdf.starts_with(b"%PDF-1.7"));
                assert!(
                    nat_warns.is_empty(),
                    "NativeVfs guillemet warnings on cmr10/cmti10: {nat_warns:?}"
                );

                let acm_src = r#"\documentclass[sigconf]{acmart}
\begin{document}
\title{Multi-sensor Fusion and Forecasting}
\author{Alice Researcher}
\affiliation{\institution{University of Testing}\country{France}}
\begin{abstract}
Guillemets «mezzo» and \textit{«cammin»}.
\end{abstract}
\maketitle
\section{Introduction}
The often cluttered pattern with Quoc and This.
\end{document}
"#
                .as_bytes();
                let mut acm_eng = ferritex_layout::IncrementalEngine::new(&nat_vfs);
                acm_eng.compile_cold(acm_src, &nat_vfs);
                let (_acm_pdf, acm_warns) =
                    write_pdf_report(acm_eng.pages(), Some(&acm_eng.fonts), Some(&nat_vfs));
                assert!(acm_warns.is_empty(), "acmart PDF warnings: {acm_warns:?}");
            }
        }
    }
}
