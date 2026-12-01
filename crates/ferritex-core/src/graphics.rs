use crate::scaled::Scaled;

/// Hyperlink target for PDF `/Annot /Subtype /Link` and SVG `<a>` elements.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LinkTarget {
    ExternalUrl(String),
    InternalDest(String),
}

/// Hierarchical PDF Bookmark (`/Outlines`) entry.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OutlineEntry {
    pub level: u8,
    pub title: String,
    pub dest: String,
    pub page_index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum DashStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDotted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum ArrowKind {
    #[default]
    None,
    End,
    Start,
    Both,
    BarEnd,
}

/// Deterministic `Scaled`-coordinate vector drawing operation inside a `VectorGraphic` box
/// (produced by `tikzpicture`, `\pdfliteral`, `\fcolorbox`, etc.).
/// Coordinates `(x, y)` are relative to the top-left corner `(0, 0)` of the `VectorGraphic` box
/// with `+x` right and `+y` down (matching `ShippedPage` coordinates).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum VectorOp {
    Path {
        points: Vec<(Scaled, Scaled)>,
        closed: bool,
        stroke_rgba: Option<u32>,
        fill_rgba: Option<u32>,
        line_width: Scaled,
        dash: DashStyle,
        arrow: ArrowKind,
    },
    CubicBezier {
        start: (Scaled, Scaled),
        c1: (Scaled, Scaled),
        c2: (Scaled, Scaled),
        end: (Scaled, Scaled),
        stroke_rgba: Option<u32>,
        line_width: Scaled,
        dash: DashStyle,
        arrow: ArrowKind,
    },
    Rect {
        x: Scaled,
        y: Scaled,
        width: Scaled,
        height: Scaled,
        corner_radius: Scaled,
        stroke_rgba: Option<u32>,
        fill_rgba: Option<u32>,
        line_width: Scaled,
        dash: DashStyle,
    },
    Ellipse {
        cx: Scaled,
        cy: Scaled,
        rx: Scaled,
        ry: Scaled,
        stroke_rgba: Option<u32>,
        fill_rgba: Option<u32>,
        line_width: Scaled,
        dash: DashStyle,
    },
    RawPdfLiteral(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GraphicFormat {
    Png,
    Jpeg,
    Pdf,
}

#[derive(Clone, Debug)]
pub struct GraphicMetadata {
    pub format: GraphicFormat,
    pub natural_width: Scaled,
    pub natural_height: Scaled,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub page_count: u32,
    pub color_components: u8,
    pub bits_per_component: u8,
    pub png_color_type: u8,
}

#[derive(Clone, Debug)]
pub struct DecodedPngData {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u8,
    pub color_type: u8,
    pub palette: Option<Vec<u8>>,
    /// Raw concatenated `IDAT` zlib stream (directly usable with `/Predictor 15` for Gray/RGB/Indexed).
    pub raw_idat_zlib: Vec<u8>,
    /// If `color_type` has alpha (`4` or `6`), split uncompressed-zlib RGB/Gray data + 8-bit Alpha `/SMask` zlib data.
    pub split_color_and_alpha_zlib: Option<(Vec<u8>, Vec<u8>, u8)>,
}

#[derive(Clone, Debug)]
pub struct ExtractedPdfForm {
    /// `[x0, y0, x1, y1]` in PDF points (`bp`).
    pub bbox_bp: [f64; 4],
    /// Raw (uncompressed) PDF content stream operators of the imported figure page.
    pub content_stream: Vec<u8>,
}

/// Inspect PNG, JPEG, or PDF graphic bytes and return exact natural dimensions (`Scaled`) + format info.
pub fn inspect_graphic_bytes(bytes: &[u8]) -> Option<GraphicMetadata> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        parse_png_metadata(bytes)
    } else if bytes.len() >= 4 && bytes[0] == 0xff && bytes[1] == 0xd8 {
        parse_jpeg_metadata(bytes)
    } else if bytes.starts_with(b"%PDF-") || find_subslice(bytes.get(..64).unwrap_or(bytes), b"%PDF-").is_some() {
        parse_pdf_metadata(bytes)
    } else {
        None
    }
}

fn parse_png_metadata(bytes: &[u8]) -> Option<GraphicMetadata> {
    if bytes.len() < 33 {
        return None;
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 8u8;
    let mut color_type = 2u8;
    let mut dpi_x = 72.0f64;
    let mut dpi_y = 72.0f64;
    let mut saw_ihdr = false;

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let ctype = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(len);
        if data_end + 4 > bytes.len() {
            break;
        }
        let chunk = &bytes[data_start..data_end];
        if ctype == b"IHDR" && chunk.len() >= 13 {
            width = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            height = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            bit_depth = chunk[8];
            color_type = chunk[9];
            saw_ihdr = true;
        } else if ctype == b"pHYs" && chunk.len() >= 9 {
            let ppu_x = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
            let ppu_y = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
            let unit = chunk[8];
            if unit == 1 && ppu_x > 0 && ppu_y > 0 {
                dpi_x = (ppu_x as f64) * 0.0254;
                dpi_y = (ppu_y as f64) * 0.0254;
            }
        } else if ctype == b"IEND" {
            break;
        }
        pos = data_end + 4;
    }

    if !saw_ihdr || width == 0 || height == 0 {
        return None;
    }

    let comps = match color_type {
        0 | 4 => 1,
        2 | 6 => 3,
        3 => 1,
        _ => 3,
    };
    // 1 inch = 72.27 TeX pt
    let w_pt = (width as f64) * 72.27 / dpi_x.max(1.0);
    let h_pt = (height as f64) * 72.27 / dpi_y.max(1.0);

    Some(GraphicMetadata {
        format: GraphicFormat::Png,
        natural_width: Scaled::from_pt_f64(w_pt),
        natural_height: Scaled::from_pt_f64(h_pt),
        pixel_width: width,
        pixel_height: height,
        page_count: 1,
        color_components: comps,
        bits_per_component: bit_depth,
        png_color_type: color_type,
    })
}

pub fn decode_png_for_pdf(bytes: &[u8]) -> Option<DecodedPngData> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.len() < 33 {
        return None;
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut bit_depth = 8u8;
    let mut color_type = 2u8;
    let mut palette: Option<Vec<u8>> = None;
    let mut raw_idat = Vec::new();

    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]) as usize;
        let ctype = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        let data_end = data_start.saturating_add(len);
        if data_end + 4 > bytes.len() {
            break;
        }
        let chunk = &bytes[data_start..data_end];
        match ctype {
            b"IHDR" if chunk.len() >= 13 => {
                width = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                height = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                bit_depth = chunk[8];
                color_type = chunk[9];
            }
            b"PLTE" => {
                palette = Some(chunk.to_vec());
            }
            b"IDAT" => {
                raw_idat.extend_from_slice(chunk);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = data_end + 4;
    }

    if width == 0 || height == 0 || raw_idat.is_empty() {
        return None;
    }

    let split_color_and_alpha_zlib = if (color_type == 6 || color_type == 4) && bit_depth == 8 {
        split_png_alpha_channels(width as usize, height as usize, color_type, &raw_idat)
    } else {
        None
    };

    Some(DecodedPngData {
        width,
        height,
        bit_depth,
        color_type,
        palette,
        raw_idat_zlib: raw_idat,
        split_color_and_alpha_zlib,
    })
}

fn split_png_alpha_channels(
    width: usize,
    height: usize,
    color_type: u8,
    idat_zlib: &[u8],
) -> Option<(Vec<u8>, Vec<u8>, u8)> {
    let bpp = if color_type == 6 { 4usize } else { 2usize };
    let color_ch = if color_type == 6 { 3usize } else { 1usize };
    let stride = width * bpp;
    let raw = zlib_decompress(idat_zlib)?;
    if raw.len() < height * (1 + stride) {
        return None;
    }

    let mut prev_row = vec![0u8; stride];
    let mut cur_row = vec![0u8; stride];
    let mut color_out = Vec::with_capacity(width * height * color_ch);
    let mut alpha_out = Vec::with_capacity(width * height);

    for y in 0..height {
        let row_off = y * (1 + stride);
        let filter = raw[row_off];
        let src = &raw[row_off + 1..row_off + 1 + stride];
        for i in 0..stride {
            let a = if i >= bpp { cur_row[i - bpp] } else { 0 };
            let b = prev_row[i];
            let c = if i >= bpp { prev_row[i - bpp] } else { 0 };
            cur_row[i] = match filter {
                0 => src[i],
                1 => src[i].wrapping_add(a),
                2 => src[i].wrapping_add(b),
                3 => src[i].wrapping_add((((a as u16) + (b as u16)) / 2) as u8),
                4 => src[i].wrapping_add(paeth_predictor(a, b, c)),
                _ => src[i],
            };
        }
        for px in 0..width {
            let base = px * bpp;
            for c_i in 0..color_ch {
                color_out.push(cur_row[base + c_i]);
            }
            alpha_out.push(cur_row[base + color_ch]);
        }
        prev_row.copy_from_slice(&cur_row);
    }

    Some((
        zlib_wrap_stored(&color_out),
        zlib_wrap_stored(&alpha_out),
        color_ch as u8,
    ))
}

#[inline]
fn paeth_predictor(a: u8, b: u8, c: u8) -> u8 {
    let p = (a as i32) + (b as i32) - (c as i32);
    let pa = (p - (a as i32)).abs();
    let pb = (p - (b as i32)).abs();
    let pc = (p - (c as i32)).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

fn parse_jpeg_metadata(bytes: &[u8]) -> Option<GraphicMetadata> {
    let mut pos = 2usize;
    let mut dpi_x = 72.0f64;
    let mut dpi_y = 72.0f64;

    while pos + 4 <= bytes.len() {
        if bytes[pos] != 0xff {
            pos += 1;
            continue;
        }
        while pos < bytes.len() && bytes[pos] == 0xff {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        if marker == 0xd8 || marker == 0xd9 || (0xd0..=0xd7).contains(&marker) || marker == 0x01 {
            continue;
        }
        if pos + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > bytes.len() {
            break;
        }
        let seg = &bytes[pos + 2..pos + seg_len];

        if marker == 0xe0 && seg.len() >= 12 && &seg[..5] == b"JFIF\0" {
            let units = seg[7];
            let xd = u16::from_be_bytes([seg[8], seg[9]]);
            let yd = u16::from_be_bytes([seg[10], seg[11]]);
            if units == 1 && xd > 0 && yd > 0 {
                dpi_x = xd as f64;
                dpi_y = yd as f64;
            } else if units == 2 && xd > 0 && yd > 0 {
                dpi_x = (xd as f64) * 2.54;
                dpi_y = (yd as f64) * 2.54;
            }
        } else if matches!(marker, 0xc0 | 0xc1 | 0xc2 | 0xc3 | 0xc9 | 0xca) && seg.len() >= 6 {
            let bpc = seg[0];
            let height = u16::from_be_bytes([seg[1], seg[2]]) as u32;
            let width = u16::from_be_bytes([seg[3], seg[4]]) as u32;
            let comps = seg[5];
            if width == 0 || height == 0 {
                return None;
            }
            let w_pt = (width as f64) * 72.27 / dpi_x.max(1.0);
            let h_pt = (height as f64) * 72.27 / dpi_y.max(1.0);
            return Some(GraphicMetadata {
                format: GraphicFormat::Jpeg,
                natural_width: Scaled::from_pt_f64(w_pt),
                natural_height: Scaled::from_pt_f64(h_pt),
                pixel_width: width,
                pixel_height: height,
                page_count: 1,
                color_components: comps,
                bits_per_component: bpc,
                png_color_type: 0,
            });
        }

        pos += seg_len;
    }
    None
}

fn parse_pdf_metadata(bytes: &[u8]) -> Option<GraphicMetadata> {
    let text = String::from_utf8_lossy(bytes);
    let bbox = parse_pdf_box(&text, "/CropBox")
        .or_else(|| parse_pdf_box(&text, "/MediaBox"))
        .or_else(|| parse_pdf_box(&text, "/BBox"))
        .unwrap_or([0.0, 0.0, 432.0, 288.0]);
    let w_bp = (bbox[2] - bbox[0]).abs().max(1.0);
    let h_bp = (bbox[3] - bbox[1]).abs().max(1.0);
    // 1 PDF bp = 72.27 / 72.0 TeX pt
    let w_pt = w_bp * (72.27 / 72.0);
    let h_pt = h_bp * (72.27 / 72.0);

    let mut pages = 0u32;
    let mut search_from = 0usize;
    while let Some(rel) = text[search_from..].find("/Type") {
        let idx = search_from + rel + 5;
        let rest = text[idx..].trim_start();
        if rest.starts_with("/Page") && !rest.starts_with("/Pages") {
            pages += 1;
        }
        search_from = idx;
    }

    Some(GraphicMetadata {
        format: GraphicFormat::Pdf,
        natural_width: Scaled::from_pt_f64(w_pt),
        natural_height: Scaled::from_pt_f64(h_pt),
        pixel_width: w_bp.round() as u32,
        pixel_height: h_bp.round() as u32,
        page_count: pages.max(1),
        color_components: 3,
        bits_per_component: 8,
        png_color_type: 0,
    })
}

fn parse_pdf_box(text: &str, key: &str) -> Option<[f64; 4]> {
    let idx = text.find(key)?;
    let after = &text[idx + key.len()..];
    let open = after.find('[')?;
    let close = after[open + 1..].find(']')?;
    let nums: Vec<f64> = after[open + 1..open + 1 + close]
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    if nums.len() >= 4 {
        Some([nums[0], nums[1], nums[2], nums[3]])
    } else {
        None
    }
}

/// Extract the first vector page stream and `/MediaBox` of a standalone `.pdf` plot so it can be
/// embedded as a native PDF 1.7 `/Subtype /Form` XObject (`\includegraphics{plot.pdf}`).
pub fn extract_pdf_page_form(bytes: &[u8]) -> Option<ExtractedPdfForm> {
    let text = String::from_utf8_lossy(bytes);
    let bbox_bp = parse_pdf_box(&text, "/CropBox")
        .or_else(|| parse_pdf_box(&text, "/MediaBox"))
        .or_else(|| parse_pdf_box(&text, "/BBox"))
        .unwrap_or([0.0, 0.0, 432.0, 288.0]);

    // Locate page `/Contents N 0 R` if present, otherwise pick the first non-metadata stream
    let target_obj_prefix = find_contents_obj_id(&text).map(|id| format!("{id} 0 obj"));

    let mut pos = 0usize;
    while let Some(obj_rel) = find_subslice(&bytes[pos..], b" 0 obj") {
        let obj_end = pos + obj_rel + 6;
        let line_start = bytes[..pos + obj_rel]
            .iter()
            .rposition(|&b| b == b'\n' || b == b'\r')
            .map(|p| p + 1)
            .unwrap_or(0);
        let obj_hdr = core::str::from_utf8(&bytes[line_start..obj_end]).unwrap_or("").trim();

        let next_endobj = find_subslice(&bytes[obj_end..], b"endobj")
            .map(|r| obj_end + r)
            .unwrap_or(bytes.len());
        let obj_body = &bytes[obj_end..next_endobj];

        let matches_target = match target_obj_prefix {
            Some(ref want) => obj_hdr == want,
            None => {
                find_subslice(obj_body, b"/Subtype /Type1").is_none()
                    && find_subslice(obj_body, b"/Type /Metadata").is_none()
                    && find_subslice(obj_body, b"/Type /XRef").is_none()
            }
        };

        if matches_target {
            if let Some(s_rel) = find_subslice(obj_body, b"stream") {
                let dict_part = String::from_utf8_lossy(&obj_body[..s_rel]);
                let mut data_start = s_rel + 6;
                if obj_body.get(data_start) == Some(&b'\r') {
                    data_start += 1;
                }
                if obj_body.get(data_start) == Some(&b'\n') {
                    data_start += 1;
                }
                if let Some(e_rel) = find_subslice(&obj_body[data_start..], b"endstream") {
                    let mut raw_stream = &obj_body[data_start..data_start + e_rel];
                    if raw_stream.ends_with(b"\r\n") {
                        raw_stream = &raw_stream[..raw_stream.len() - 2];
                    } else if raw_stream.ends_with(b"\n") || raw_stream.ends_with(b"\r") {
                        raw_stream = &raw_stream[..raw_stream.len() - 1];
                    }
                    let decoded = if dict_part.contains("/FlateDecode") {
                        zlib_decompress(raw_stream)?
                    } else {
                        raw_stream.to_vec()
                    };
                    return Some(ExtractedPdfForm {
                        bbox_bp,
                        content_stream: decoded,
                    });
                }
            }
        }
        pos = (next_endobj + 6).min(bytes.len());
    }

    None
}

fn find_contents_obj_id(text: &str) -> Option<u32> {
    let idx = text.find("/Contents")?;
    let rest = text[idx + 9..].trim_start();
    let rest = rest.strip_prefix('[').unwrap_or(rest).trim_start();
    let mut parts = rest.split_whitespace();
    let id = parts.next()?.parse::<u32>().ok()?;
    let gen = parts.next()?;
    let r = parts.next()?;
    if gen == "0" && r.starts_with('R') {
        Some(id)
    } else {
        None
    }
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Pure-Rust Base64 encoder for embedding PNG/JPEG previews directly into SVG `data:` URIs.
pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// Wrap raw bytes in a valid RFC 1950 zlib stream using uncompressed DEFLATE stored blocks + Adler-32.
pub fn zlib_wrap_stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + (data.len() / 65535 + 1) * 5 + 6);
    // CMF = 0x78 (Deflate, 32K window), FLG = 0x01 (check bits so 0x7801 % 31 == 0)
    out.push(0x78);
    out.push(0x01);

    let chunks: Vec<&[u8]> = if data.is_empty() {
        vec![&[]]
    } else {
        data.chunks(65535).collect()
    };
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_final = idx + 1 == chunks.len();
        out.push(if is_final { 0x01 } else { 0x00 });
        let len = chunk.len() as u16;
        let nlen = !len;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&nlen.to_le_bytes());
        out.extend_from_slice(chunk);
    }

    let adler = adler32(data);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in data {
        a = (a + (byte as u32)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Pure-Rust RFC 1950 (zlib) + RFC 1951 (DEFLATE stored, fixed Huffman, and dynamic Huffman) decompressor.
pub fn zlib_decompress(input: &[u8]) -> Option<Vec<u8>> {
    if input.len() < 6 {
        return None;
    }
    let cmf = input[0];
    let flg = input[1];
    if (cmf & 0x0f) != 8 || (((cmf as u16) << 8 | (flg as u16)) % 31) != 0 {
        return None;
    }
    let mut start = 2usize;
    if (flg & 0x20) != 0 {
        start += 4;
    }
    if start >= input.len() {
        return None;
    }
    deflate_decompress(&input[start..input.len().saturating_sub(4)])
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bit_buf: u32,
    bit_cnt: u8,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bit_buf: 0,
            bit_cnt: 0,
        }
    }

    fn ensure(&mut self, n: u8) -> bool {
        while self.bit_cnt < n {
            if self.byte_pos >= self.data.len() {
                return false;
            }
            self.bit_buf |= (self.data[self.byte_pos] as u32) << self.bit_cnt;
            self.byte_pos += 1;
            self.bit_cnt += 8;
        }
        true
    }

    fn read_bits(&mut self, n: u8) -> Option<u32> {
        if n == 0 {
            return Some(0);
        }
        if !self.ensure(n) {
            return None;
        }
        let val = self.bit_buf & ((1u32 << n) - 1);
        self.bit_buf >>= n;
        self.bit_cnt -= n;
        Some(val)
    }

    fn align_byte(&mut self) {
        let drop = self.bit_cnt % 8;
        self.bit_buf >>= drop;
        self.bit_cnt -= drop;
    }

    fn read_u16_aligned(&mut self) -> Option<u16> {
        let lo = self.read_bits(8)? as u16;
        let hi = self.read_bits(8)? as u16;
        Some(lo | (hi << 8))
    }
}

struct HuffmanTree {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl HuffmanTree {
    fn from_lengths(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l as usize >= 16 {
                return None;
            }
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        let mut total = 0u16;
        for bits in 1..16 {
            offsets[bits] = total;
            total += counts[bits];
        }
        let mut symbols = vec![0u16; total as usize];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                let idx = offsets[l as usize] as usize;
                symbols[idx] = sym as u16;
                offsets[l as usize] += 1;
            }
        }
        Some(Self { counts, symbols })
    }

    fn decode(&self, br: &mut BitReader<'_>) -> Option<u16> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0i32;
        for len in 1..16usize {
            code |= br.read_bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return self.symbols.get((index + (code - first)) as usize).copied();
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }
}

fn deflate_decompress(data: &[u8]) -> Option<Vec<u8>> {
    const LEN_BASE: [u16; 29] = [
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
    ];
    const CL_ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];

    let mut br = BitReader::new(data);
    let mut out = Vec::new();

    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                let len = br.read_u16_aligned()? as usize;
                let nlen = br.read_u16_aligned()?;
                if (len as u16) != !nlen {
                    return None;
                }
                for _ in 0..len {
                    out.push(br.read_bits(8)? as u8);
                }
            }
            1 | 2 => {
                let (lit_tree, dist_tree) = if btype == 1 {
                    let mut ll = vec![0u8; 288];
                    ll[0..144].fill(8);
                    ll[144..256].fill(9);
                    ll[256..280].fill(7);
                    ll[280..288].fill(8);
                    let dl = vec![5u8; 32];
                    (HuffmanTree::from_lengths(&ll)?, HuffmanTree::from_lengths(&dl)?)
                } else {
                    let hlit = (br.read_bits(5)? as usize) + 257;
                    let hdist = (br.read_bits(5)? as usize) + 1;
                    let hclen = (br.read_bits(4)? as usize) + 4;
                    let mut cl_lens = [0u8; 19];
                    for i in 0..hclen {
                        cl_lens[CL_ORDER[i]] = br.read_bits(3)? as u8;
                    }
                    let cl_tree = HuffmanTree::from_lengths(&cl_lens)?;
                    let mut all_lens = Vec::with_capacity(hlit + hdist);
                    while all_lens.len() < hlit + hdist {
                        let sym = cl_tree.decode(&mut br)?;
                        match sym {
                            0..=15 => all_lens.push(sym as u8),
                            16 => {
                                let prev = *all_lens.last()?;
                                let rep = (br.read_bits(2)? as usize) + 3;
                                for _ in 0..rep {
                                    all_lens.push(prev);
                                }
                            }
                            17 => {
                                let rep = (br.read_bits(3)? as usize) + 3;
                                for _ in 0..rep {
                                    all_lens.push(0);
                                }
                            }
                            18 => {
                                let rep = (br.read_bits(7)? as usize) + 11;
                                for _ in 0..rep {
                                    all_lens.push(0);
                                }
                            }
                            _ => return None,
                        }
                    }
                    if all_lens.len() < hlit + hdist {
                        return None;
                    }
                    (
                        HuffmanTree::from_lengths(&all_lens[..hlit])?,
                        HuffmanTree::from_lengths(&all_lens[hlit..hlit + hdist])?,
                    )
                };

                loop {
                    let sym = lit_tree.decode(&mut br)?;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let l_idx = (sym as usize).checked_sub(257)?;
                        if l_idx >= LEN_BASE.len() {
                            return None;
                        }
                        let length = (LEN_BASE[l_idx] as usize)
                            + (br.read_bits(LEN_EXTRA[l_idx])? as usize);
                        let d_sym = dist_tree.decode(&mut br)? as usize;
                        if d_sym >= DIST_BASE.len() {
                            return None;
                        }
                        let dist = (DIST_BASE[d_sym] as usize)
                            + (br.read_bits(DIST_EXTRA[d_sym])? as usize);
                        if dist == 0 || dist > out.len() {
                            return None;
                        }
                        let start = out.len() - dist;
                        for k in 0..length {
                            let b = out[start + k];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return None,
        }
        if bfinal == 1 {
            break;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zlib_roundtrip_and_png_rgba_inspection() {
        let payload = b"Ferritex Milestone 4 pure-Rust zlib & PNG RGBA verification!";
        let wrapped = zlib_wrap_stored(payload);
        let unpacked = zlib_decompress(&wrapped).expect("decompress stored zlib");
        assert_eq!(unpacked, payload);

        // Build a valid 2x2 RGBA PNG in memory (filter 0 rows)
        let mut raw_rows = Vec::new();
        // Row 0: filter=0, 2 RGBA pixels
        raw_rows.extend_from_slice(&[0, 255, 0, 0, 200, 0, 255, 0, 128]);
        // Row 1: filter=0, 2 RGBA pixels
        raw_rows.extend_from_slice(&[0, 0, 0, 255, 255, 255, 255, 0, 64]);
        let idat = zlib_wrap_stored(&raw_rows);

        let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n"[..]);
        let push_chunk = |buf: &mut Vec<u8>, ctype: &[u8; 4], data: &[u8]| {
            buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
            buf.extend_from_slice(ctype);
            buf.extend_from_slice(data);
            buf.extend_from_slice(&0u32.to_be_bytes()); // CRC placeholder
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        push_chunk(&mut png, b"IHDR", &ihdr);
        push_chunk(&mut png, b"IDAT", &idat);
        push_chunk(&mut png, b"IEND", &[]);

        let meta = inspect_graphic_bytes(&png).expect("inspect PNG");
        assert_eq!(meta.format, GraphicFormat::Png);
        assert_eq!(meta.pixel_width, 2);
        assert_eq!(meta.pixel_height, 2);
        assert_eq!(meta.png_color_type, 6);

        let decoded = decode_png_for_pdf(&png).expect("decode PNG");
        let (rgb_z, alpha_z, ch) = decoded.split_color_and_alpha_zlib.expect("split RGBA");
        assert_eq!(ch, 3);
        assert_eq!(zlib_decompress(&alpha_z).unwrap(), vec![200, 128, 255, 64]);
        assert_eq!(zlib_decompress(&rgb_z).unwrap().len(), 12);
    }

    #[test]
    fn jpeg_and_pdf_xobject_metadata_parsing() {
        // Minimal JPEG header: SOI + APP0 JFIF (144 DPI) + SOF0 (144x72 RGB)
        let jpeg: &[u8] = &[
            0xff, 0xd8, // SOI
            0xff, 0xe0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 1, 1, 1, 0x00, 144, 0x00, 144, 0, 0,
            0xff, 0xc0, 0x00, 0x11, 8, 0x00, 72, 0x00, 144, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0,
            0xff, 0xd9,
        ];
        let jmeta = inspect_graphic_bytes(jpeg).expect("inspect JPEG");
        assert_eq!(jmeta.format, GraphicFormat::Jpeg);
        assert_eq!(jmeta.pixel_width, 144);
        assert_eq!(jmeta.pixel_height, 72);
        assert!((jmeta.natural_width.to_pt_f64() - 72.27).abs() < 0.05);

        let pdf_fig = b"%PDF-1.7\n1 0 obj\n<< /Type /Page /MediaBox [0 0 200 100] /Contents 2 0 R >>\nendobj\n2 0 obj\n<< /Length 22 >>\nstream\n0 0 200 100 re S\nendstream\nendobj\n%%EOF\n";
        let pmeta = inspect_graphic_bytes(pdf_fig).expect("inspect PDF");
        assert_eq!(pmeta.format, GraphicFormat::Pdf);
        assert_eq!(pmeta.page_count, 1);
        let form = extract_pdf_page_form(pdf_fig).expect("extract PDF Form XObject");
        assert_eq!(form.bbox_bp, [0.0, 0.0, 200.0, 100.0]);
        assert!(String::from_utf8_lossy(&form.content_stream).contains("200 100 re S"));
    }
}
