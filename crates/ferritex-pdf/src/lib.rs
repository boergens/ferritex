use std::collections::HashMap;
use std::fmt::Write as _;

use ferritex_core::{
    decode_png_for_pdf, extract_pdf_page_form, inspect_graphic_bytes, ArrowKind, DashStyle,
    FontKey, FontStyle, GraphicFormat, LinkTarget, OutlineEntry, Scaled, VectorOp,
};
use ferritex_fonts::{FontSystem, ParsedPfb};
use ferritex_layout::{LayoutElement, ShippedPage};
use ferritex_vfs::VirtualFileSystem;

/// Zero-asset convenience wrapper (uses Standard 14 Type1 fonts when VFS `.pfb` outlines aren't passed).
pub fn write_pdf(pages: &[ShippedPage]) -> Vec<u8> {
    write_pdf_with_fonts(pages, None, None)
}

struct PdfFontSlotSpec {
    alias: &'static str,
    style: Option<FontStyle>,
    default_tfm: &'static str,
    fallback_base: &'static str,
}

/// Writes a spec-compliant PDF 1.7 document, embedding genuine Type1 `.pfb` Computer Modern,
/// Virtual Font (`ptmr7t.vf` -> `utmr8a.pfb`), and `StandardSymL` (`usyr.pfb`) vector font outlines
/// (`/FontFile` + `/FontDescriptor` + exact TFM `/Widths`) whenever `vfs` provides `.pfb` binaries!
pub fn write_pdf_with_fonts(
    pages: &[ShippedPage],
    fonts: Option<&FontSystem>,
    vfs: Option<&dyn VirtualFileSystem>,
) -> Vec<u8> {
    let specs: &[PdfFontSlotSpec] = &[
        PdfFontSlotSpec {
            alias: "F1",
            style: Some(FontStyle::Roman),
            default_tfm: "cmr10",
            fallback_base: "Times-Roman",
        },
        PdfFontSlotSpec {
            alias: "F2",
            style: Some(FontStyle::Bold),
            default_tfm: "cmbx10",
            fallback_base: "Times-Bold",
        },
        PdfFontSlotSpec {
            alias: "F3",
            style: Some(FontStyle::Italic),
            default_tfm: "cmti10",
            fallback_base: "Times-Italic",
        },
        PdfFontSlotSpec {
            alias: "F4",
            style: Some(FontStyle::BoldItalic),
            default_tfm: "cmbxti10",
            fallback_base: "Times-BoldItalic",
        },
        PdfFontSlotSpec {
            alias: "F5",
            style: Some(FontStyle::Typewriter),
            default_tfm: "cmtt10",
            fallback_base: "Courier",
        },
        PdfFontSlotSpec {
            alias: "F6",
            style: None,
            default_tfm: "psyr",
            fallback_base: "Symbol",
        },
    ];

    // Resolve active TFM / Virtual Font -> Type1 `.pfb` for F1..F6
    let mut embedded_pfbs: Vec<Option<(String, ParsedPfb, bool)>> = Vec::with_capacity(specs.len());
    for sp in specs {
        let resolved_tfm = if let (Some(st), Some(fs)) = (sp.style, fonts) {
            let slot = st as u16;
            if let Some(vf) = fs.virtual_font(slot) {
                vf.default_subfont
                    .and_then(|id| vf.subfonts.get(&id))
                    .map(|mf| mf.tfm_name.clone())
                    .unwrap_or_else(|| fs.slot_tfm_name(slot).to_string())
            } else {
                fs.slot_tfm_name(slot).to_string()
            }
        } else {
            sp.default_tfm.to_string()
        };

        if let Some(v) = vfs {
            if let Some((ps_name, pfb_arc)) = v.read_pfb_for_tfm(&resolved_tfm) {
                if let Ok(parsed) = ParsedPfb::parse(&pfb_arc) {
                    let is_ot1_cm = ps_name.starts_with("CM");
                    embedded_pfbs.push(Some((ps_name, parsed, is_ot1_cm)));
                    continue;
                }
            }
        }
        embedded_pfbs.push(None);
    }

    let is_ot1_text: [bool; 6] = core::array::from_fn(|i| {
        embedded_pfbs
            .get(i)
            .and_then(|o| o.as_ref())
            .map_or(false, |(_, _, is_cm)| *is_cm)
    });

    let mut pdf: Vec<u8> = Vec::with_capacity(pages.len() * 4096 + 229_376);
    pdf.extend_from_slice(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n");

    // Dynamic PDF object allocator (`1` = Catalog, `2` = Pages)
    let mut offsets: Vec<usize> = vec![0, 0, 0];
    let alloc_obj = |offsets: &mut Vec<usize>| -> usize {
        let id = offsets.len();
        offsets.push(0);
        id
    };

    // Allocate shared OT1+WinAnsi hybrid Encoding object if any CM font is embedded
    let cm_enc_obj_id = if is_ot1_text.iter().any(|&b| b) {
        let eid = alloc_obj(&mut offsets);
        offsets[eid] = pdf.len();
        let enc_dict = format!(
            "{eid} 0 obj\n<< /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [ 18 /grave /acute /caron /breve /macron /ring /cedilla 25 /germandbls /ae /oe /oslash /AE /OE /Oslash 39 /quoteright 129 /hungarumlaut /tilde /dieresis /suppress /circumflex /dotaccent ] >>\nendobj\n"
        );
        pdf.extend_from_slice(enc_dict.as_bytes());
        Some(eid)
    } else {
        None
    };

    // Allocate font objects (+ optional `/FontDescriptor` and `/FontFile` stream objects)
    let mut font_res_entries = String::new();
    for (idx, sp) in specs.iter().enumerate() {
        let font_obj_id = alloc_obj(&mut offsets);
        let _ = write!(font_res_entries, "/{} {font_obj_id} 0 R ", sp.alias);

        if let Some((ref ps_name, ref parsed_pfb, is_cm)) = embedded_pfbs[idx] {
            let desc_obj_id = alloc_obj(&mut offsets);
            let file_obj_id = alloc_obj(&mut offsets);
            let is_symbol = sp.style.is_none();

            let first_char = if is_cm { 0u16 } else { 32u16 };
            let mut widths_str = String::with_capacity(1200);
            let st = sp.style.unwrap_or(FontStyle::Roman);
            let ref_size = Scaled::from_pt_int(1000);
            for code in first_char..=255u16 {
                let w_thousandths = if is_symbol {
                    550
                } else if let Some(fs) = fonts {
                    if code == 32 {
                        fs.space_glue(FontKey::styled(st, ref_size))
                            .width
                            .to_pt_f64()
                            .round() as i32
                    } else if code <= 127 {
                        fs.glyph(FontKey::styled(st, ref_size), code as u8)
                            .width
                            .to_pt_f64()
                            .round() as i32
                    } else if code == 0x96 {
                        500 // endash
                    } else if code == 0x97 {
                        1000 // emdash
                    } else {
                        500
                    }
                } else {
                    500
                };
                let _ = write!(widths_str, "{w_thousandths} ");
            }

            let italic_angle = if matches!(st, FontStyle::Italic | FontStyle::BoldItalic) {
                -12
            } else {
                0
            };
            let flags = if is_symbol {
                4
            } else if st == FontStyle::Typewriter {
                33
            } else {
                32
            };

            let enc_clause = if is_symbol {
                String::new()
            } else if is_cm {
                format!(" /Encoding {} 0 R", cm_enc_obj_id.unwrap())
            } else {
                String::from(" /Encoding /WinAnsiEncoding")
            };

            offsets[font_obj_id] = pdf.len();
            let f_dict = format!(
                "{font_obj_id} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /{ps_name} /FirstChar {first_char} /LastChar 255 /Widths [ {widths_str}] /FontDescriptor {desc_obj_id} 0 R{enc_clause} >>\nendobj\n"
            );
            pdf.extend_from_slice(f_dict.as_bytes());

            offsets[desc_obj_id] = pdf.len();
            let d_dict = format!(
                "{desc_obj_id} 0 obj\n<< /Type /FontDescriptor /FontName /{ps_name} /Flags {flags} /FontBBox [-40 -250 1009 750] /ItalicAngle {italic_angle} /Ascent 694 /Descent -194 /CapHeight 683 /StemV 70 /FontFile {file_obj_id} 0 R >>\nendobj\n"
            );
            pdf.extend_from_slice(d_dict.as_bytes());

            offsets[file_obj_id] = pdf.len();
            let stream_hdr = format!(
                "{file_obj_id} 0 obj\n<< /Length {} /Length1 {} /Length2 {} /Length3 {} >>\nstream\n",
                parsed_pfb.raw_stream.len(),
                parsed_pfb.length1,
                parsed_pfb.length2,
                parsed_pfb.length3,
            );
            pdf.extend_from_slice(stream_hdr.as_bytes());
            pdf.extend_from_slice(&parsed_pfb.raw_stream);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");
        } else {
            offsets[font_obj_id] = pdf.len();
            let encoding = if sp.fallback_base == "Symbol" {
                ""
            } else {
                " /Encoding /WinAnsiEncoding"
            };
            let f_str = format!(
                "{font_obj_id} 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /{}{} >>\nendobj\n",
                sp.fallback_base, encoding
            );
            pdf.extend_from_slice(f_str.as_bytes());
        }
    }

    // Pre-scan all pages for:
    //  1) Unique external graphics (`PNG`, `JPEG`, and `.pdf` Form XObjects)
    //  2) Named destinations (`\label`, `\section`, `\bibitem`, `\pdfdest`)
    //  3) Hierarchical PDF Bookmarks (`/Outlines`)
    let mut xobj_map: HashMap<String, EmbeddedXObjectInfo> = HashMap::new();
    let mut xobj_res_entries = String::new();
    let mut next_xobj_num = 1u32;

    if let Some(v) = vfs {
        for page in pages {
            for el in &page.elements {
                if let LayoutElement::Image { asset_path, .. } = el {
                    if xobj_map.contains_key(asset_path) {
                        continue;
                    }
                    if let Some(bytes) = v.read_file(asset_path) {
                        if let Some(info) = embed_xobject_asset(
                            &bytes,
                            next_xobj_num,
                            &font_res_entries,
                            &mut pdf,
                            &mut offsets,
                        ) {
                            let _ = write!(xobj_res_entries, "/{} {} 0 R ", info.alias, info.obj_id);
                            xobj_map.insert(asset_path.clone(), info);
                            next_xobj_num += 1;
                        }
                    }
                }
            }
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

    // Emit Page + Content Stream + `/Annots` Link objects
    for (p_idx, page) in pages.iter().enumerate() {
        let page_obj_id = page_obj_ids[p_idx];
        let stream_obj_id = stream_obj_ids[p_idx];

        let w_bp = page.page_width.to_bp_f64();
        let h_bp = page.page_height.to_bp_f64();
        let stream_bytes = build_page_content_stream(page, w_bp, h_bp, &is_ot1_text, &xobj_map);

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
            "{stream_obj_id} 0 obj\n<< /Length {} >>\nstream\n",
            stream_bytes.len()
        );
        pdf.extend_from_slice(hdr.as_bytes());
        pdf.extend_from_slice(&stream_bytes);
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
    for &off in &offsets[1..] {
        let row = format!("{off:010} 00000 n \n");
        pdf.extend_from_slice(row.as_bytes());
    }

    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
        total_objs + 1
    );
    pdf.extend_from_slice(trailer.as_bytes());
    pdf
}

struct EmbeddedXObjectInfo {
    alias: String,
    obj_id: usize,
    /// `None` for `/Subtype /Image` (unit square `[0,1]x[0,1]`); `Some([x0, y0, x1, y1])` for `/Subtype /Form`.
    form_bbox_bp: Option<[f64; 4]>,
}

fn embed_xobject_asset(
    bytes: &[u8],
    xobj_num: u32,
    font_res_entries: &str,
    pdf: &mut Vec<u8>,
    offsets: &mut Vec<usize>,
) -> Option<EmbeddedXObjectInfo> {
    let meta = inspect_graphic_bytes(bytes)?;
    let alias = format!("Im{xobj_num}");

    match meta.format {
        GraphicFormat::Jpeg => {
            let obj_id = offsets.len();
            offsets.push(pdf.len());
            let cs = match meta.color_components {
                1 => "/DeviceGray",
                4 => "/DeviceCMYK",
                _ => "/DeviceRGB",
            };
            let hdr = format!(
                "{obj_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {cs} /BitsPerComponent {} /Filter /DCTDecode /Length {} >>\nstream\n",
                meta.pixel_width,
                meta.pixel_height,
                meta.bits_per_component.max(8),
                bytes.len()
            );
            pdf.extend_from_slice(hdr.as_bytes());
            pdf.extend_from_slice(bytes);
            pdf.extend_from_slice(b"\nendstream\nendobj\n");
            Some(EmbeddedXObjectInfo {
                alias,
                obj_id,
                form_bbox_bp: None,
            })
        }
        GraphicFormat::Png => {
            let png = decode_png_for_pdf(bytes)?;
            if let Some((color_zlib, alpha_zlib, color_ch)) = png.split_color_and_alpha_zlib {
                let smask_id = offsets.len();
                offsets.push(pdf.len());
                let smask_hdr = format!(
                    "{smask_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                    png.width,
                    png.height,
                    alpha_zlib.len()
                );
                pdf.extend_from_slice(smask_hdr.as_bytes());
                pdf.extend_from_slice(&alpha_zlib);
                pdf.extend_from_slice(b"\nendstream\nendobj\n");

                let obj_id = offsets.len();
                offsets.push(pdf.len());
                let cs = if color_ch == 1 {
                    "/DeviceGray"
                } else {
                    "/DeviceRGB"
                };
                let hdr = format!(
                    "{obj_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {cs} /BitsPerComponent 8 /SMask {smask_id} 0 R /Filter /FlateDecode /Length {} >>\nstream\n",
                    png.width,
                    png.height,
                    color_zlib.len()
                );
                pdf.extend_from_slice(hdr.as_bytes());
                pdf.extend_from_slice(&color_zlib);
                pdf.extend_from_slice(b"\nendstream\nendobj\n");
                Some(EmbeddedXObjectInfo {
                    alias,
                    obj_id,
                    form_bbox_bp: None,
                })
            } else {
                let obj_id = offsets.len();
                offsets.push(pdf.len());
                let (cs_spec, colors_n) = match png.color_type {
                    0 => (String::from("/DeviceGray"), 1u8),
                    3 => {
                        let pal = png.palette.as_deref().unwrap_or(&[]);
                        let max_idx = (pal.len() / 3).saturating_sub(1);
                        let mut hex = String::with_capacity(pal.len() * 2 + 2);
                        hex.push('<');
                        for &b in pal {
                            let _ = write!(hex, "{b:02X}");
                        }
                        hex.push('>');
                        (format!("[ /Indexed /DeviceRGB {max_idx} {hex} ]"), 1u8)
                    }
                    _ => (String::from("/DeviceRGB"), 3u8),
                };
                let hdr = format!(
                    "{obj_id} 0 obj\n<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace {cs_spec} /BitsPerComponent {} /Filter /FlateDecode /DecodeParms << /Predictor 15 /Colors {colors_n} /BitsPerComponent {} /Columns {} >> /Length {} >>\nstream\n",
                    png.width,
                    png.height,
                    png.bit_depth,
                    png.bit_depth,
                    png.width,
                    png.raw_idat_zlib.len()
                );
                pdf.extend_from_slice(hdr.as_bytes());
                pdf.extend_from_slice(&png.raw_idat_zlib);
                pdf.extend_from_slice(b"\nendstream\nendobj\n");
                Some(EmbeddedXObjectInfo {
                    alias,
                    obj_id,
                    form_bbox_bp: None,
                })
            }
        }
        GraphicFormat::Pdf => {
            let form = extract_pdf_page_form(bytes)?;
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
            Some(EmbeddedXObjectInfo {
                alias,
                obj_id,
                form_bbox_bp: Some(form.bbox_bp),
            })
        }
    }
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

enum TjPiece {
    Bytes(Vec<u8>),
    Adjust(i32),
}

fn build_page_content_stream(
    page: &ShippedPage,
    page_w_bp: f64,
    page_h_bp: f64,
    is_ot1_text: &[bool; 6],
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
                let size_bp = font.size_sp.to_bp_f64();
                let (slot_idx, base_alias) = match font.style {
                    FontStyle::Roman => (0usize, "F1"),
                    FontStyle::Bold => (1usize, "F2"),
                    FontStyle::Italic | FontStyle::MathItalic => (2usize, "F3"),
                    FontStyle::BoldItalic => (3usize, "F4"),
                    FontStyle::Typewriter => (4usize, "F5"),
                    FontStyle::MathSymbol | FontStyle::MathExtension => (5usize, "F6"),
                };
                let ot1_cm = is_ot1_text[slot_idx];
                let is_tt = base_alias == "F5";
                let tt_space_thousandths = if is_tt {
                    if ot1_cm { 525 } else { 600 }
                } else {
                    333
                };
                let mut cur_x_bp = x_bp;
                let has_hz = font.expand_permille != 0;
                let hz_scale = 1.0 + (font.expand_permille as f64) / 1000.0;

                for (use_symbol_font, pieces, advance_thousandths) in segment_pdf_tj_pieces(
                    text,
                    base_alias == "F6",
                    ot1_cm,
                    is_tt,
                    tt_space_thousandths,
                ) {
                    let alias = if use_symbol_font { "F6" } else { base_alias };
                    if has_hz {
                        let tz_pct = hz_scale * 100.0;
                        let _ = write!(
                            s,
                            "BT {tz_pct:.1} Tz /{alias} {size_bp:.2} Tf {cur_x_bp:.3} {y_bp:.3} Td ["
                        );
                    } else {
                        let _ = write!(
                            s,
                            "BT /{alias} {size_bp:.2} Tf {cur_x_bp:.3} {y_bp:.3} Td ["
                        );
                    }
                    for piece in pieces {
                        match piece {
                            TjPiece::Bytes(b) => write_pdf_literal_bytes(&mut s, &b),
                            TjPiece::Adjust(adj) => {
                                let _ = write!(s, " {adj} ");
                            }
                        }
                    }
                    if has_hz {
                        s.push_str("] TJ 100 Tz ET\n");
                    } else {
                        s.push_str("] TJ ET\n");
                    }
                    cur_x_bp += size_bp * hz_scale * (advance_thousandths as f64) / 1000.0;
                }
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
                let _ = write!(s, "{x_bp:.3} {y_bp:.3} {w_bp:.3} {h_bp:.3} re f\n");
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
    let _ = writeln!(out, "{r:.3} {g:.3} {b:.3} rg {r:.3} {g:.3} {b:.3} RG");
}

fn push_byte_to_pieces(pieces: &mut Vec<TjPiece>, b: u8) {
    if let Some(TjPiece::Bytes(last)) = pieces.last_mut() {
        last.push(b);
    } else {
        pieces.push(TjPiece::Bytes(vec![b]));
    }
}

fn segment_pdf_tj_pieces(
    text: &str,
    force_symbol: bool,
    ot1_cm: bool,
    is_tt: bool,
    space_thousandths: i32,
) -> Vec<(bool, Vec<TjPiece>, i32)> {
    let mut segments: Vec<(bool, Vec<TjPiece>, i32)> = Vec::new();
    let ensure_seg = |segments: &mut Vec<(bool, Vec<TjPiece>, i32)>, is_sym: bool| {
        if segments.last().map_or(true, |(s, _, _)| *s != is_sym) {
            segments.push((is_sym, Vec::new(), 0));
        }
    };

    for ch in text.chars() {
        if ch == ' ' && !force_symbol {
            ensure_seg(&mut segments, false);
            let seg = segments.last_mut().unwrap();
            seg.1.push(TjPiece::Adjust(-space_thousandths));
            seg.2 += space_thousandths;
            continue;
        }
        if ch == '\u{2016}' {
            // Double norm bar `\|` using `StandardSymL` (`F6`) `/bar`
            ensure_seg(&mut segments, true);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, b'|');
            seg.1.push(TjPiece::Adjust(280));
            push_byte_to_pieces(&mut seg.1, b'|');
            seg.2 += 500;
            continue;
        }
        if ch == '\u{2113}' {
            // `\ell`
            ensure_seg(&mut segments, false);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, b'l');
            seg.2 += 278;
            continue;
        }
        if ch == '\u{22a4}' {
            // `\top` transpose symbol
            ensure_seg(&mut segments, false);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, b'T');
            seg.2 += 650;
            continue;
        }
        if matches!(ch, '\u{25b7}' | '\u{25b8}' | '\u{25b9}') {
            // Algorithmic right-pointing comment triangle `▷`
            ensure_seg(&mut segments, true);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, 0xae);
            seg.2 += 600;
            continue;
        }
        if ch == '\u{226a}' || ch == '\u{226b}' {
            // `\ll` (`≪`) and `\gg` (`≫`) via tight pair in `StandardSymL`
            let sym_b = if ch == '\u{226a}' { b'<' } else { b'>' };
            ensure_seg(&mut segments, true);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, sym_b);
            seg.1.push(TjPiece::Adjust(220));
            push_byte_to_pieces(&mut seg.1, sym_b);
            seg.2 += 780;
            continue;
        }

        // In 7-bit OT1 Computer Modern proportional fonts (`cmr10.pfb`, NOT `cmtt10.pfb`!),
        // `{`, `}`, `|`, `<`, `>`, `\`, `_` and `…`/`×`/`±`/`÷`/`¬`/`°`/`µ` route to `StandardSymL` (`F6`)!
        if ot1_cm && !force_symbol && !is_tt {
            if ch == '_' {
                ensure_seg(&mut segments, false);
                let seg = segments.last_mut().unwrap();
                push_byte_to_pieces(&mut seg.1, b'-');
                seg.2 += 333;
                continue;
            }
            let sym_override = match ch {
                '{' => Some(b'{'),
                '}' => Some(b'}'),
                '|' => Some(b'|'),
                '<' => Some(b'<'),
                '>' => Some(b'>'),
                '\\' => Some(b'\\'),
                '\u{2026}' => Some(0xbc),
                '\u{00d7}' => Some(0xb4), // /multiply
                '\u{00b1}' => Some(0xb1), // /plusminus
                '\u{00f7}' => Some(0xb8), // /divide
                '\u{00ac}' => Some(0xd8), // /logicalnot
                '\u{00b0}' => Some(0xb0), // /degree
                '\u{00b5}' => Some(0x6d), // /mu
                _ => None,
            };
            if let Some(sb) = sym_override {
                ensure_seg(&mut segments, true);
                let seg = segments.last_mut().unwrap();
                push_byte_to_pieces(&mut seg.1, sb);
                seg.2 += if ch == '\u{2026}' { 1000 } else { 520 };
                continue;
            }
        }

        // OT1 Computer Modern composite accents (`Erdős`, `Poincaré`, `Hölder`, `Łojasiewicz`, etc.)
        // OR Hungarian double-acute (`ő` / `ű`) in 8-bit WinAnsi fonts!
        if let Some((acc_slot, kern_adj, base_byte)) = ot1_composite_accent(ch, ot1_cm) {
            ensure_seg(&mut segments, false);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, acc_slot);
            seg.1.push(TjPiece::Adjust(kern_adj));
            push_byte_to_pieces(&mut seg.1, base_byte);
            seg.2 += if base_byte.is_ascii_uppercase() { 680 } else { 500 };
            continue;
        }

        if ot1_cm {
            if let Some(ot1_b) = ot1_direct_special(ch) {
                ensure_seg(&mut segments, false);
                let seg = segments.last_mut().unwrap();
                push_byte_to_pieces(&mut seg.1, ot1_b);
                seg.2 += 550;
                continue;
            }
        }

        if let Some(win) = win_ansi_byte(ch) {
            ensure_seg(&mut segments, force_symbol);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, win);
            seg.2 += 500;
        } else if let Some(sym) = adobe_symbol_byte(ch) {
            ensure_seg(&mut segments, true);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, sym);
            seg.2 += 550;
        } else {
            ensure_seg(&mut segments, false);
            let seg = segments.last_mut().unwrap();
            push_byte_to_pieces(&mut seg.1, b'?');
            seg.2 += 500;
        }
    }
    segments
}

fn ot1_direct_special(ch: char) -> Option<u8> {
    Some(match ch {
        '\u{00df}' => 25, // germandbls
        '\u{00e6}' => 26, // ae
        '\u{0153}' => 27, // oe
        '\u{00f8}' => 28, // oslash
        '\u{00c6}' => 29, // AE
        '\u{0152}' => 30, // OE
        '\u{00d8}' => 31, // Oslash
        _ => return None,
    })
}

fn ot1_composite_accent(ch: char, ot1_cm: bool) -> Option<(u8, i32, u8)> {
    // Hungarian double acute (`ő`, `ű`) & Polish stroke (`Ł`, `ł`) fallback for 8-bit WinAnsi fonts;
    // when `ot1_cm` is true, ALL accented letters composite OT1 accent slots over base ASCII!
    if !ot1_cm {
        return match ch {
            '\u{0151}' => Some((b'"', 500, b'o')),
            '\u{0171}' => Some((b'"', 500, b'u')),
            '\u{0141}' => Some((b'-', 260, b'L')),
            '\u{0142}' => Some((b'-', 300, b'l')),
            _ => None,
        };
    }
    Some(match ch {
        // Polish suppressed-L stroke (`132 /suppress`) — `Łojasiewicz`!
        '\u{0142}' => (132, 278, b'l'),
        '\u{0141}' => (132, 160, b'L'),
        // Grave (`18`)
        '\u{00e0}' => (18, 500, b'a'),
        '\u{00e8}' => (18, 500, b'e'),
        '\u{00ec}' => (18, 500, b'i'),
        '\u{00f2}' => (18, 500, b'o'),
        '\u{00f9}' => (18, 500, b'u'),
        // Acute (`19`)
        '\u{00e1}' => (19, 500, b'a'),
        '\u{00c1}' => (19, 420, b'A'),
        '\u{0107}' => (19, 500, b'c'),
        '\u{00e9}' => (19, 500, b'e'),
        '\u{00c9}' => (19, 420, b'E'),
        '\u{00ed}' => (19, 500, b'i'),
        '\u{00f3}' => (19, 500, b'o'),
        '\u{015b}' => (19, 500, b's'),
        '\u{00fa}' => (19, 500, b'u'),
        '\u{00fd}' => (19, 500, b'y'),
        // Caron (`20`)
        '\u{010d}' => (20, 500, b'c'),
        '\u{010c}' => (20, 420, b'C'),
        '\u{0161}' => (20, 500, b's'),
        '\u{0160}' => (20, 420, b'S'),
        '\u{017e}' => (20, 500, b'z'),
        '\u{017d}' => (20, 420, b'Z'),
        // Macron (`22`)
        '\u{0101}' => (22, 500, b'a'),
        '\u{0113}' => (22, 500, b'e'),
        '\u{014d}' => (22, 500, b'o'),
        // Circumflex (`133`)
        '\u{00e2}' => (133, 500, b'a'),
        '\u{00ea}' => (133, 500, b'e'),
        '\u{00ee}' => (133, 500, b'i'),
        '\u{00f4}' => (133, 500, b'o'),
        '\u{00fb}' => (133, 500, b'u'),
        // Hungarumlaut (`129`) — `Erdős`!
        '\u{0151}' => (129, 500, b'o'),
        '\u{0150}' => (129, 420, b'O'),
        '\u{0171}' => (129, 500, b'u'),
        '\u{0170}' => (129, 420, b'U'),
        // Tilde (`130`)
        '\u{00e3}' => (130, 500, b'a'),
        '\u{00f1}' => (130, 500, b'n'),
        '\u{00f5}' => (130, 500, b'o'),
        // Dieresis / Umlaut (`131`) — `Hölder`!
        '\u{00e4}' => (131, 500, b'a'),
        '\u{00c4}' => (131, 420, b'A'),
        '\u{00eb}' => (131, 500, b'e'),
        '\u{00ef}' => (131, 500, b'i'),
        '\u{00f6}' => (131, 500, b'o'),
        '\u{00d6}' => (131, 420, b'O'),
        '\u{00fc}' => (131, 500, b'u'),
        '\u{00dc}' => (131, 420, b'U'),
        _ => return None,
    })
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

fn adobe_symbol_byte(ch: char) -> Option<u8> {
    Some(match ch {
        '\u{03b1}' => 0x61,
        '\u{03b2}' => 0x62,
        '\u{03b3}' => 0x67,
        '\u{03b4}' => 0x64,
        '\u{03b5}' => 0x65,
        '\u{03b6}' => 0x7a,
        '\u{03b7}' => 0x68,
        '\u{03b8}' => 0x71,
        '\u{03b9}' => 0x69,
        '\u{03ba}' => 0x6b,
        '\u{03bb}' => 0x6c,
        '\u{03bc}' => 0x6d,
        '\u{03bd}' => 0x6e,
        '\u{03be}' => 0x78,
        '\u{03c0}' => 0x70,
        '\u{03c1}' => 0x72,
        '\u{03c3}' => 0x73,
        '\u{03c4}' => 0x74,
        '\u{03c5}' => 0x75,
        '\u{03c6}' => 0x66,
        '\u{03c7}' => 0x63,
        '\u{03c8}' => 0x79,
        '\u{03c9}' => 0x77,
        '\u{0393}' => 0x47,
        '\u{0394}' => 0x44,
        '\u{0398}' => 0x51,
        '\u{039b}' => 0x4c,
        '\u{039e}' => 0x58,
        '\u{03a0}' => 0x50,
        '\u{03a3}' => 0x53,
        '\u{03a5}' => 0xa1,
        '\u{03a6}' => 0x46,
        '\u{03a8}' => 0x59,
        '\u{03a9}' => 0x57,
        '\u{2211}' => 0xe5,
        '\u{220f}' => 0xd5,
        '\u{222b}' => 0xf2,
        '\u{221a}' => 0xd6,
        '\u{2212}' => 0x2d,
        '\u{2217}' => 0x2a,
        '\u{2216}' => b'\\',
        '\u{223c}' => b'~',
        '\u{2264}' => 0xa3,
        '\u{2265}' => 0xb3,
        '\u{2260}' => 0xb9,
        '\u{2248}' | '\u{2243}' | '\u{2245}' => 0xbb,
        '\u{2261}' | '\u{225c}' => 0xba,
        '\u{221d}' => 0xb5,
        '\u{221e}' => 0xa5,
        '\u{2202}' => 0xb6,
        '\u{2207}' => 0xd1,
        '\u{2208}' => 0xce,
        '\u{220b}' => 0x27,
        '\u{2209}' => 0xcf,
        '\u{2282}' | '\u{228a}' => 0xcc,
        '\u{2283}' | '\u{228b}' => 0xc9,
        '\u{2286}' => 0xcd,
        '\u{2287}' => 0xca,
        '\u{222a}' | '\u{22c3}' => 0xc8,
        '\u{2229}' | '\u{22c2}' => 0xc7,
        '\u{2295}' | '\u{2a01}' => 0xc5,
        '\u{2297}' | '\u{2a02}' => 0xc4,
        '\u{2227}' | '\u{22c0}' => 0xd9,
        '\u{2228}' | '\u{22c1}' => 0xda,
        '\u{22a5}' => 0x5e,
        '\u{22c5}' | '\u{2022}' => 0xd7,
        '\u{2192}' | '\u{21a6}' | '\u{21aa}' | '\u{21a0}' => 0xae,
        '\u{2190}' => 0xac,
        '\u{2194}' => 0xab,
        '\u{21d0}' => 0xdc,
        '\u{21d2}' => 0xde,
        '\u{21d4}' => 0xdb,
        '\u{2200}' => 0x22,
        '\u{2203}' => 0x24,
        '\u{2205}' => 0xc6,
        '\u{2135}' => 0xc0,
        '\u{2111}' => 0xc1,
        '\u{211c}' => 0xc2,
        '\u{2118}' => 0xc3,
        '\u{27e8}' => 0xe1,
        '\u{27e9}' => 0xf1,
        '\u{2308}' => 0xe9,
        '\u{2309}' => 0xf9,
        '\u{230a}' => 0xeb,
        '\u{230b}' => 0xfb,
        '\u{25a1}' | '\u{25a0}' => 0xe0,
        _ => return None,
    })
}
