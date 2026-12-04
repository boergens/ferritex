use crate::bytes::ByteReader;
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
    /// JPEG with an Adobe `APP14` marker and four components: the CMYK samples are stored
    /// inverted (Photoshop convention) and need `/Decode [1 0 1 0 1 0 1 0]` in PDF.
    pub jpeg_adobe_inverted_cmyk: bool,
}

/// One image sample stream ready for a PDF image XObject with `/Filter /FlateDecode`.
#[derive(Clone, Debug)]
pub struct PdfImageData {
    /// Bits per component (1, 2, 4, 8 or 16).
    pub bits_per_component: u8,
    /// Components per pixel in `zlib` (1 = gray / palette index, 3 = RGB).
    pub colors: u8,
    pub zlib: Vec<u8>,
    /// Rows carry PNG filter bytes: the XObject needs
    /// `/DecodeParms << /Predictor 15 /Colors colors /BitsPerComponent bpc /Columns width >>`.
    pub png_predictor: bool,
}

/// A PNG decoded (and fully validated) for embedding as a PDF image XObject.
#[derive(Clone, Debug)]
pub struct DecodedPngData {
    pub width: u32,
    pub height: u32,
    /// Bit depth of the source PNG.
    pub bit_depth: u8,
    /// PNG color type of the source (0 gray, 2 RGB, 3 palette, 4 gray+alpha, 6 RGBA).
    pub color_type: u8,
    pub interlaced: bool,
    /// RGB palette (`/Indexed /DeviceRGB`) when `color.colors == 1` samples are indices.
    pub palette: Option<Vec<u8>>,
    /// Color samples (alpha removed).
    pub color: PdfImageData,
    /// `/SMask` (gray): the alpha channel (8 or 16 bit), or 8-bit alpha derived from a `tRNS`
    /// chunk (palette alpha table, or the gray/RGB color key). A color-key `/Mask` would be
    /// smaller, but viewers (poppler) ignore it on 16-bit images; pdfTeX also uses an SMask.
    pub smask: Option<PdfImageData>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct ImageCrop {
    /// Cropped region `[llx, lly, urx, ury]` relative to `(0, 0)` at the graphic's bottom-left.
    pub llx: Scaled,
    pub lly: Scaled,
    pub urx: Scaled,
    pub ury: Scaled,
    /// Full natural dimensions `(nat_w, nat_h)` of the uncropped graphic at measurement time.
    pub nat_w: Scaled,
    pub nat_h: Scaled,
    /// Whether `clip` (`clip` / `clip=true` / `\includegraphics*`) is active.
    pub clip: bool,
}

#[derive(Clone, Debug)]
pub struct ExtractedPdfForm {
    /// `[x0, y0, x1, y1]` in PDF points (`bp`).
    pub bbox_bp: [f64; 4],
    /// Raw (uncompressed) PDF content stream operators of the imported figure page.
    pub content_stream: Vec<u8>,
    /// Selected 1-based page's PDF object ID in the source file (if resolved via `/Page` tree).
    pub page_obj_id: Option<u32>,
}

/// Inspect PNG, JPEG, or PDF graphic bytes and return exact natural dimensions (`Scaled`) + format info.
pub fn inspect_graphic_bytes(bytes: &[u8]) -> Option<GraphicMetadata> {
    inspect_graphic_page_bytes(bytes, 1)
}

/// Inspect PNG, JPEG, or a specific 1-based `page_num` of PDF graphic bytes.
pub fn inspect_graphic_page_bytes(bytes: &[u8], page_num: u32) -> Option<GraphicMetadata> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        parse_png_metadata(bytes)
    } else if bytes.len() >= 4 && bytes[0] == 0xff && bytes[1] == 0xd8 {
        parse_jpeg_metadata(bytes)
    } else if bytes.starts_with(b"%PDF-") || find_subslice(bytes.get(..64).unwrap_or(bytes), b"%PDF-").is_some() {
        parse_pdf_metadata(bytes, page_num)
    } else {
        None
    }
}

fn parse_png_metadata(bytes: &[u8]) -> Option<GraphicMetadata> {
    let png = parse_png(bytes, false).ok()?;
    let (mut dpi_x, mut dpi_y) = (72.0f64, 72.0f64);
    if let Some((ppu_x, ppu_y)) = png.pixels_per_meter {
        dpi_x = (ppu_x as f64) * 0.0254;
        dpi_y = (ppu_y as f64) * 0.0254;
    }
    let comps = match png.color_type {
        2 | 6 => 3,
        _ => 1,
    };
    // 1 inch = 72.27 TeX pt
    let w_pt = (png.width as f64) * 72.27 / dpi_x.max(1.0);
    let h_pt = (png.height as f64) * 72.27 / dpi_y.max(1.0);

    Some(GraphicMetadata {
        format: GraphicFormat::Png,
        natural_width: Scaled::from_pt_f64(w_pt),
        natural_height: Scaled::from_pt_f64(h_pt),
        pixel_width: png.width,
        pixel_height: png.height,
        page_count: 1,
        color_components: comps,
        bits_per_component: png.bit_depth,
        png_color_type: png.color_type,
        jpeg_adobe_inverted_cmyk: false,
    })
}

const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
/// Largest decoded (unfiltered) PNG accepted: 512 MiB of samples.
const MAX_PNG_PIXEL_BYTES: u64 = 512 << 20;

/// PNG header information plus the concatenated `IDAT` data.
struct ParsedPng {
    width: u32,
    height: u32,
    bit_depth: u8,
    color_type: u8,
    interlaced: bool,
    palette: Option<Vec<u8>>,
    trns: Option<Vec<u8>>,
    pixels_per_meter: Option<(u32, u32)>,
    idat: Vec<u8>,
}

impl ParsedPng {
    fn channels(&self) -> u64 {
        match self.color_type {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        }
    }

    fn bits_per_pixel(&self) -> u64 {
        self.channels() * self.bit_depth as u64
    }

    /// Bytes per row of `w` pixels (without the filter byte).
    fn row_bytes(&self, w: u64) -> u64 {
        (w * self.bits_per_pixel()).div_ceil(8)
    }
}

/// Walk the PNG chunks. Critical chunks must have a valid CRC; ancillary chunks with a bad
/// CRC are skipped (as libpng does). A file that ends early stops the walk; missing image
/// data is then caught when the `IDAT` stream is inflated.
fn parse_png(bytes: &[u8], collect_idat: bool) -> Result<ParsedPng, String> {
    let mut r = ByteReader::new(bytes);
    if r.bytes(8).ok() != Some(&PNG_SIGNATURE[..]) {
        return Err("not a PNG file".into());
    }
    let mut png: Option<ParsedPng> = None;
    let mut saw_idat = false;
    while let Ok(len) = r.u32_be() {
        if len > 0x7fff_ffff {
            return Err("PNG chunk length exceeds 2^31-1".into());
        }
        let Ok(kind) = r.array::<4>() else { break };
        let Ok(data) = r.bytes(len as usize) else {
            break;
        };
        let Ok(crc) = r.u32_be() else { break };
        let critical = kind[0] & 0x20 == 0;
        if crate::zlib::crc32_update(crate::zlib::crc32(&kind), data) != crc {
            if critical {
                return Err(format!(
                    "CRC error in PNG {} chunk",
                    String::from_utf8_lossy(&kind)
                ));
            }
            continue;
        }
        if &kind == b"IHDR" {
            if png.is_some() || data.len() != 13 {
                return Err("invalid PNG IHDR chunk".into());
            }
            png = Some(parse_ihdr(data)?);
            continue;
        }
        let Some(p) = png.as_mut() else {
            return Err("PNG does not start with an IHDR chunk".into());
        };
        match &kind {
            b"PLTE" => {
                let max_entries = if p.color_type == 3 {
                    1usize << p.bit_depth
                } else {
                    256
                };
                if data.is_empty() || data.len() % 3 != 0 || data.len() / 3 > max_entries {
                    return Err("invalid PNG PLTE chunk".into());
                }
                p.palette = Some(data.to_vec());
            }
            b"tRNS" => {
                let ok = match p.color_type {
                    0 => data.len() == 2,
                    2 => data.len() == 6,
                    3 => data.len() <= 256,
                    // Not allowed with an alpha channel; libpng ignores it.
                    _ => false,
                };
                if ok {
                    p.trns = Some(data.to_vec());
                }
            }
            b"pHYs" if data.len() == 9 => {
                let ppu_x = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
                let ppu_y = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
                if data[8] == 1 && ppu_x > 0 && ppu_y > 0 {
                    p.pixels_per_meter = Some((ppu_x, ppu_y));
                }
            }
            b"IDAT" => {
                saw_idat = true;
                if collect_idat {
                    p.idat.extend_from_slice(data);
                }
            }
            b"IEND" => break,
            _ if critical => {
                return Err(format!(
                    "unknown critical PNG chunk {}",
                    String::from_utf8_lossy(&kind)
                ));
            }
            _ => {}
        }
    }
    let p = png.ok_or("PNG has no IHDR chunk")?;
    if !saw_idat {
        return Err("PNG has no image data".into());
    }
    if p.color_type == 3 && p.palette.is_none() {
        return Err("palette PNG without a PLTE chunk".into());
    }
    Ok(p)
}

fn parse_ihdr(d: &[u8]) -> Result<ParsedPng, String> {
    let width = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
    let height = u32::from_be_bytes([d[4], d[5], d[6], d[7]]);
    let (bit_depth, color_type) = (d[8], d[9]);
    if width == 0 || height == 0 || width > 0x7fff_ffff || height > 0x7fff_ffff {
        return Err(format!("invalid PNG size {width}x{height}"));
    }
    let depth_ok = match color_type {
        0 => matches!(bit_depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(bit_depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(bit_depth, 8 | 16),
        _ => false,
    };
    if !depth_ok {
        return Err(format!(
            "invalid PNG color type {color_type} / bit depth {bit_depth}"
        ));
    }
    if d[10] != 0 || d[11] != 0 || d[12] > 1 {
        return Err("unsupported PNG compression, filter or interlace method".into());
    }
    Ok(ParsedPng {
        width,
        height,
        bit_depth,
        color_type,
        interlaced: d[12] == 1,
        palette: None,
        trns: None,
        pixels_per_meter: None,
        idat: Vec::new(),
    })
}

/// Adam7 passes: `(x0, y0, dx, dy)`.
const ADAM7: [(u64, u64, u64, u64); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];

/// Pass geometry `(x0, y0, dx, dy, width, height)` of every non-empty pass.
fn png_passes(p: &ParsedPng) -> Vec<(u64, u64, u64, u64, u64, u64)> {
    let (w, h) = (p.width as u64, p.height as u64);
    if !p.interlaced {
        return vec![(0, 0, 1, 1, w, h)];
    }
    ADAM7
        .iter()
        .map(|&(x0, y0, dx, dy)| {
            let pw = if w > x0 { (w - x0).div_ceil(dx) } else { 0 };
            let ph = if h > y0 { (h - y0).div_ceil(dy) } else { 0 };
            (x0, y0, dx, dy, pw, ph)
        })
        .filter(|&(.., pw, ph)| pw > 0 && ph > 0)
        .collect()
}

/// Inflate `p.idat` with the exact expected size cap and Adler-32 verification.
fn png_inflate_idat(
    p: &ParsedPng,
    passes: &[(u64, u64, u64, u64, u64, u64)],
) -> Result<Vec<u8>, String> {
    let full_row = p.row_bytes(p.width as u64);
    let out_len = full_row * p.height as u64;
    if out_len > MAX_PNG_PIXEL_BYTES {
        return Err(format!(
            "PNG is too large ({}x{} pixels, {out_len} bytes of samples)",
            p.width, p.height
        ));
    }
    let expected: u64 = passes
        .iter()
        .map(|&(.., pw, ph)| ph * (1 + p.row_bytes(pw)))
        .sum();
    // libpng only warns about surplus image data ("Too much image data"), so a little is
    // tolerated and ignored; the cap still stops decompression bombs early.
    let cap = expected.saturating_add(expected.min(1 << 20)) as usize;
    let raw = crate::zlib::zlib_decompress_limited(&p.idat, cap)
        .map_err(|e| format!("PNG image data: {e}"))?;
    if (raw.len() as u64) < expected {
        return Err("PNG image data is truncated".into());
    }
    Ok(raw)
}

/// Inflate (with the exact expected size as cap, verifying Adler-32), unfilter and, for
/// Adam7 images, deinterlace. Returns `height` rows of `row_bytes(width)` packed samples.
fn png_decode_pixels(p: &ParsedPng) -> Result<Vec<u8>, String> {
    let passes = png_passes(p);
    let raw = png_inflate_idat(p, &passes)?;
    let full_row = p.row_bytes(p.width as u64) as usize;
    let out_len = full_row * p.height as usize;
    let bpp = (p.bits_per_pixel() / 8).max(1) as usize;
    if !p.interlaced {
        let mut out = vec![0u8; out_len];
        let mut src = 0usize;
        for j in 0..p.height as usize {
            let filter = raw[src];
            let raw_row = &raw[src + 1..src + 1 + full_row];
            src += 1 + full_row;
            if j == 0 {
                let zero = vec![0u8; full_row];
                unfilter_row_into(filter, raw_row, &mut out[..full_row], &zero, bpp)?;
            } else {
                let (before, rest) = out.split_at_mut(j * full_row);
                let prev = &before[(j - 1) * full_row..j * full_row];
                let dst = &mut rest[..full_row];
                unfilter_row_into(filter, raw_row, dst, prev, bpp)?;
            }
        }
        return Ok(out);
    }
    let mut out = vec![0u8; out_len];
    let mut src = 0usize;
    for &(x0, y0, dx, dy, pw, ph) in &passes {
        let rb = p.row_bytes(pw) as usize;
        let mut prev = vec![0u8; rb];
        let mut cur = vec![0u8; rb];
        for j in 0..ph as usize {
            let filter = raw[src];
            let raw_row = &raw[src + 1..src + 1 + rb];
            src += 1 + rb;
            unfilter_row_into(filter, raw_row, &mut cur, &prev, bpp)?;
            let y = (y0 + j as u64 * dy) as usize;
            let row = &mut out[y * full_row..(y + 1) * full_row];
            scatter_pass_row(p, &cur, row, x0, dx, pw);
            core::mem::swap(&mut prev, &mut cur);
        }
    }
    Ok(out)
}

/// Copy the pixels of one Adam7 pass row into their places in a full-width row.
fn scatter_pass_row(p: &ParsedPng, src: &[u8], dst: &mut [u8], x0: u64, dx: u64, pw: u64) {
    let bits = p.bits_per_pixel() as usize;
    if bits >= 8 {
        let bpp = bits / 8;
        for i in 0..pw as usize {
            let x = x0 as usize + i * dx as usize;
            dst[x * bpp..(x + 1) * bpp].copy_from_slice(&src[i * bpp..(i + 1) * bpp]);
        }
    } else {
        // 1, 2 or 4 bits, single channel.
        let mask = (1u8 << bits) - 1;
        for i in 0..pw as usize {
            let sb = i * bits;
            let v = (src[sb / 8] >> (8 - bits - sb % 8)) & mask;
            let db = (x0 as usize + i * dx as usize) * bits;
            dst[db / 8] |= v << (8 - bits - db % 8);
        }
    }
}

fn unfilter_row_into(
    filter: u8,
    src: &[u8],
    dst: &mut [u8],
    prev: &[u8],
    bpp: usize,
) -> Result<(), String> {
    let head = bpp.min(src.len());
    match filter {
        0 => dst.copy_from_slice(src),
        1 => {
            dst[..head].copy_from_slice(&src[..head]);
            for i in head..src.len() {
                dst[i] = src[i].wrapping_add(dst[i - bpp]);
            }
        }
        2 => {
            for ((d, &s), &b) in dst.iter_mut().zip(src).zip(prev) {
                *d = s.wrapping_add(b);
            }
        }
        3 => {
            for i in 0..head {
                dst[i] = src[i].wrapping_add(prev[i] >> 1);
            }
            for i in head..src.len() {
                dst[i] = src[i].wrapping_add(((dst[i - bpp] as u16 + prev[i] as u16) >> 1) as u8);
            }
        }
        4 => {
            for i in 0..head {
                dst[i] = src[i].wrapping_add(prev[i]);
            }
            for i in head..src.len() {
                dst[i] = src[i].wrapping_add(paeth_predictor(dst[i - bpp], prev[i], prev[i - bpp]));
            }
        }
        other => return Err(format!("invalid PNG filter type {other}")),
    }
    Ok(())
}

#[cfg(test)]
fn unfilter_row(filter: u8, cur: &mut [u8], prev: &[u8], bpp: usize) -> Result<(), String> {
    let src = cur.to_vec();
    unfilter_row_into(filter, &src, cur, prev, bpp)
}

/// PNG-filter `height` rows of `row_bytes` (adaptive per-row choice on small images, Sub filter
/// on large images) for a `/Predictor 15` stream.
fn png_filter_rows(pixels: &[u8], row_bytes: usize, height: usize, bpp: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(height * (row_bytes + 1));
    if pixels.len() > 256_000 {
        let head = bpp.min(row_bytes);
        for y in 0..height {
            let cur = &pixels[y * row_bytes..(y + 1) * row_bytes];
            out.push(1u8);
            out.extend_from_slice(&cur[..head]);
            for i in head..row_bytes {
                out.push(cur[i].wrapping_sub(cur[i - bpp]));
            }
        }
        return out;
    }
    let zero = vec![0u8; row_bytes];
    let mut cand = vec![0u8; row_bytes];
    let mut best = vec![0u8; row_bytes];
    for y in 0..height {
        let cur = &pixels[y * row_bytes..(y + 1) * row_bytes];
        let prev = if y == 0 {
            &zero[..]
        } else {
            &pixels[(y - 1) * row_bytes..y * row_bytes]
        };
        let mut best_score = u64::MAX;
        let mut best_filter = 0u8;
        let filter_count = if pixels.len() > 1_000_000 { 3u8 } else { 5u8 };
        for filter in 0..filter_count {
            for i in 0..row_bytes {
                let a = if i >= bpp { cur[i - bpp] } else { 0 };
                let b = prev[i];
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                let pred = match filter {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((a as u16 + b as u16) / 2) as u8,
                    _ => paeth_predictor(a, b, c),
                };
                cand[i] = cur[i].wrapping_sub(pred);
            }
            let score: u64 = cand.iter().map(|&v| (v as i8).unsigned_abs() as u64).sum();
            if score < best_score {
                best_score = score;
                best_filter = filter;
                best.copy_from_slice(&cand);
            }
        }
        out.push(best_filter);
        out.extend_from_slice(&best);
    }
    out
}

/// Predictor-filter and compress packed sample rows.
fn encode_samples(pixels: &[u8], width: u32, height: u32, colors: u8, bpc: u8) -> PdfImageData {
    let bits = colors as usize * bpc as usize;
    let row_bytes = (width as usize * bits).div_ceil(8);
    let bpp = (bits / 8).max(1);
    let filtered = png_filter_rows(pixels, row_bytes, height as usize, bpp);
    PdfImageData {
        bits_per_component: bpc,
        colors,
        zlib: crate::zlib::zlib_compress_large(&filtered),
        png_predictor: true,
    }
}

/// Split a non-interlaced alpha PNG (`color_type` 4 or 6) directly from its raw PNG-filtered
/// rows into separate `/Predictor 15` color and `/SMask` streams:
/// every PNG predictor (`0..=4`) predicts each byte exclusively from the same channel at `-bpp`
/// (left), `prev` (above), and `prev - bpp` (upper-left), never mixing channels. Preserving each
/// row's filter tag while compacting color in-place inside `raw` avoids unfiltering, re-filtering,
/// and allocating a second full-image color buffer.
fn decode_alpha_png_direct(p: &ParsedPng) -> Result<(PdfImageData, PdfImageData), String> {
    let passes = [(0u64, 0u64, 1u64, 1u64, p.width as u64, p.height as u64)];
    let mut raw = png_inflate_idat(p, &passes)?;
    let (w, h, bd, ct) = (p.width as usize, p.height as usize, p.bit_depth, p.color_type);
    let colors = if ct == 6 { 3usize } else { 1 };
    let sample = bd as usize / 8;
    let bpp = (colors + 1) * sample;
    let rb = w * bpp;
    let color_bpp = colors * sample;
    let color_rb = w * color_bpp;
    let alpha_rb = w * sample;

    let mut filtered_alpha = vec![0u8; h * (1 + alpha_rb)];
    let mut src_row = 0usize;
    let mut color_dst = 0usize;
    let mut alpha_dst = 0usize;

    if ct == 6 && sample == 1 {
        for _ in 0..h {
            let filter = raw[src_row];
            if filter > 4 {
                return Err(format!("invalid PNG filter type {filter}"));
            }
            raw[color_dst] = filter;
            filtered_alpha[alpha_dst] = filter;
            let mut s = src_row + 1;
            let mut cd = color_dst + 1;
            let ad_slice = &mut filtered_alpha[alpha_dst + 1..alpha_dst + 1 + w];
            let mut x = 0usize;
            while x + 4 <= w {
                let p0 = [raw[s], raw[s + 1], raw[s + 2], raw[s + 3]];
                let p1 = [raw[s + 4], raw[s + 5], raw[s + 6], raw[s + 7]];
                let p2 = [raw[s + 8], raw[s + 9], raw[s + 10], raw[s + 11]];
                let p3 = [raw[s + 12], raw[s + 13], raw[s + 14], raw[s + 15]];
                raw[cd..cd + 12].copy_from_slice(&[
                    p0[0], p0[1], p0[2], p1[0], p1[1], p1[2], p2[0], p2[1], p2[2], p3[0], p3[1],
                    p3[2],
                ]);
                ad_slice[x..x + 4].copy_from_slice(&[p0[3], p1[3], p2[3], p3[3]]);
                s += 16;
                cd += 12;
                x += 4;
            }
            while x < w {
                let r = raw[s];
                let g = raw[s + 1];
                let b = raw[s + 2];
                ad_slice[x] = raw[s + 3];
                raw[cd] = r;
                raw[cd + 1] = g;
                raw[cd + 2] = b;
                s += 4;
                cd += 3;
                x += 1;
            }
            src_row += 1 + rb;
            color_dst += 1 + color_rb;
            alpha_dst += 1 + alpha_rb;
        }
    } else {
        for _ in 0..h {
            let filter = raw[src_row];
            if filter > 4 {
                return Err(format!("invalid PNG filter type {filter}"));
            }
            raw[color_dst] = filter;
            filtered_alpha[alpha_dst] = filter;
            let mut s = src_row + 1;
            let mut cd = color_dst + 1;
            let mut ad = alpha_dst + 1;
            for _ in 0..w {
                raw.copy_within(s..s + color_bpp, cd);
                filtered_alpha[ad..ad + sample].copy_from_slice(&raw[s + color_bpp..s + bpp]);
                s += bpp;
                cd += color_bpp;
                ad += sample;
            }
            src_row += 1 + rb;
            color_dst += 1 + color_rb;
            alpha_dst += 1 + alpha_rb;
        }
    }
    raw.truncate(color_dst);

    #[cfg(not(target_arch = "wasm32"))]
    let (color_zlib, alpha_zlib) = if raw.len() + filtered_alpha.len() >= (1 << 20) {
        crate::parallel::par_join(
            crate::parallel::WORKER_STACK_SMALL,
            || crate::zlib::zlib_compress_large(&raw),
            || crate::zlib::zlib_compress_large(&filtered_alpha),
        )
    } else {
        (
            crate::zlib::zlib_compress(&raw),
            crate::zlib::zlib_compress(&filtered_alpha),
        )
    };
    #[cfg(target_arch = "wasm32")]
    let (color_zlib, alpha_zlib) = (
        crate::zlib::zlib_compress(&raw),
        crate::zlib::zlib_compress(&filtered_alpha),
    );
    drop(filtered_alpha);
    let smask = PdfImageData {
        bits_per_component: bd,
        colors: 1,
        zlib: alpha_zlib,
        png_predictor: true,
    };
    let color = PdfImageData {
        bits_per_component: bd,
        colors: colors as u8,
        zlib: color_zlib,
        png_predictor: true,
    };
    Ok((color, smask))
}

/// Decode and validate a PNG and prepare it for a PDF image XObject.
///
/// Every PNG is inflated (output capped at the size implied by `IHDR`, Adler-32 checked) and
/// unfiltered, so corrupt files are refused rather than embedded. Non-interlaced images
/// without alpha keep their original `IDAT` stream (`/Predictor 15`); interlaced (Adam7)
/// images are deinterlaced; alpha channels (8 and 16 bit) and `tRNS` transparency become an
/// `/SMask`. Re-encoded data is compressed with [`crate::zlib::zlib_compress`].
pub fn decode_png_for_pdf(bytes: &[u8]) -> Result<DecodedPngData, String> {
    let mut png = parse_png(bytes, true)?;
    let (w, h, bd, ct) = (png.width, png.height, png.bit_depth, png.color_type);

    // Fast path 1: non-interlaced PNG without alpha or tRNS keeps its original IDAT stream;
    // inflate + check row filter bytes (`<= 4`) without allocating or unfiltering pixel rows.
    if !png.interlaced && png.trns.is_none() && !matches!(ct, 4 | 6) {
        let passes = [(0u64, 0u64, 1u64, 1u64, w as u64, h as u64)];
        let raw = png_inflate_idat(&png, &passes)?;
        let stride = 1 + png.row_bytes(w as u64) as usize;
        for j in 0..h as usize {
            let filter = raw[j * stride];
            if filter > 4 {
                return Err(format!("invalid PNG filter type {filter}"));
            }
        }
        drop(raw);
        let colors = if ct == 2 { 3u8 } else { 1 };
        return Ok(DecodedPngData {
            width: w,
            height: h,
            bit_depth: bd,
            color_type: ct,
            interlaced: false,
            palette: png.palette.take(),
            color: PdfImageData {
                bits_per_component: bd,
                colors,
                zlib: core::mem::take(&mut png.idat),
                png_predictor: true,
            },
            smask: None,
        });
    }

    // Fast path 2: non-interlaced RGBA / Gray+Alpha PNG split directly from raw filter rows.
    if !png.interlaced && matches!(ct, 4 | 6) {
        let (color, smask) = decode_alpha_png_direct(&png)?;
        return Ok(DecodedPngData {
            width: w,
            height: h,
            bit_depth: bd,
            color_type: ct,
            interlaced: false,
            palette: png.palette.take(),
            color,
            smask: Some(smask),
        });
    }

    let pixels = png_decode_pixels(&png)?;
    let mut smask = None;

    let color = match ct {
        4 | 6 => {
            let colors = if ct == 6 { 3usize } else { 1 };
            let sample = bd as usize / 8;
            let px = (colors + 1) * sample;
            let n = w as usize * h as usize;
            let mut color = Vec::with_capacity(n * colors * sample);
            let mut alpha = Vec::with_capacity(n * sample);
            for p in pixels.chunks_exact(px) {
                color.extend_from_slice(&p[..colors * sample]);
                alpha.extend_from_slice(&p[colors * sample..]);
            }
            smask = Some(encode_samples(&alpha, w, h, 1, bd));
            encode_samples(&color, w, h, colors as u8, bd)
        }
        _ => {
            let colors = if ct == 2 { 3u8 } else { 1 };
            if let Some(trns) = png.trns.as_deref() {
                smask = Some(trns_alpha_mask(&pixels, w, h, bd, ct, trns));
            }
            if png.interlaced {
                encode_samples(&pixels, w, h, colors, bd)
            } else {
                // The original IDAT rows are already PNG-predicted.
                PdfImageData {
                    bits_per_component: bd,
                    colors,
                    zlib: core::mem::take(&mut png.idat),
                    png_predictor: true,
                }
            }
        }
    };

    Ok(DecodedPngData {
        width: w,
        height: h,
        bit_depth: bd,
        color_type: ct,
        interlaced: png.interlaced,
        palette: png.palette.take(),
        color,
        smask,
    })
}

/// 8-bit `/SMask` from a `tRNS` chunk: the per-index alpha table of a palette image, or the
/// single transparent gray/RGB color (compared at full sample precision).
fn trns_alpha_mask(pixels: &[u8], w: u32, h: u32, bd: u8, ct: u8, trns: &[u8]) -> PdfImageData {
    let channels = if ct == 2 { 3 } else { 1 };
    let bits = bd as usize;
    let row_bytes = (w as usize * channels * bits).div_ceil(8);
    let max = (1u32 << bits) - 1;
    let key: Vec<u32> = trns
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_be_bytes(c) as u32 & max)
        .collect();
    let sample = |row: &[u8], i: usize| -> u32 {
        match bits {
            16 => u16::from_be_bytes([row[2 * i], row[2 * i + 1]]) as u32,
            8 => row[i] as u32,
            _ => {
                let b = i * bits;
                ((row[b / 8] >> (8 - bits - b % 8)) as u32) & max
            }
        }
    };
    let mut alpha = Vec::with_capacity(w as usize * h as usize);
    for row in pixels.chunks_exact(row_bytes) {
        for x in 0..w as usize {
            let a = if ct == 3 {
                trns.get(sample(row, x) as usize).copied().unwrap_or(255)
            } else if (0..channels).all(|c| key.get(c) == Some(&sample(row, x * channels + c))) {
                0
            } else {
                255
            };
            alpha.push(a);
        }
    }
    encode_samples(&alpha, w, h, 1, 8)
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

/// Scan JPEG marker segments up to the first scan (`SOS`): `SOF` for size and components,
/// `JFIF` `APP0` for the resolution, Adobe `APP14` for inverted CMYK.
fn parse_jpeg_metadata(bytes: &[u8]) -> Option<GraphicMetadata> {
    let mut r = ByteReader::at(bytes, 2).ok()?;
    let mut dpi_x = 72.0f64;
    let mut dpi_y = 72.0f64;
    let mut adobe = false;
    // (bits per component, width, height, components)
    let mut frame: Option<(u8, u32, u32, u8)> = None;

    while let Ok(b) = r.u8() {
        if b != 0xff {
            continue;
        }
        while r.peek_u8() == Some(0xff) {
            r.skip(1).ok()?;
        }
        let Ok(marker) = r.u8() else { break };
        if marker == 0xd8 || (0xd0..=0xd7).contains(&marker) || marker == 0x01 || marker == 0 {
            continue;
        }
        if marker == 0xd9 || marker == 0xda {
            // EOI, or SOS: entropy-coded data follows; every header segment has been seen.
            break;
        }
        let Ok(seg_len) = r.u16_be() else { break };
        let Some(body_len) = (seg_len as usize).checked_sub(2) else {
            break;
        };
        let Ok(seg) = r.bytes(body_len) else { break };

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
        } else if marker == 0xee && seg.len() >= 5 && &seg[..5] == b"Adobe" {
            adobe = true;
        } else if matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
            && seg.len() >= 6
            && frame.is_none()
        {
            let bpc = seg[0];
            let height = u16::from_be_bytes([seg[1], seg[2]]) as u32;
            let width = u16::from_be_bytes([seg[3], seg[4]]) as u32;
            let comps = seg[5];
            if width == 0 || height == 0 || !matches!(comps, 1 | 3 | 4) {
                return None;
            }
            frame = Some((bpc, width, height, comps));
        }
    }

    let (bpc, width, height, comps) = frame?;
    let w_pt = (width as f64) * 72.27 / dpi_x.max(1.0);
    let h_pt = (height as f64) * 72.27 / dpi_y.max(1.0);
    Some(GraphicMetadata {
        format: GraphicFormat::Jpeg,
        natural_width: Scaled::from_pt_f64(w_pt),
        natural_height: Scaled::from_pt_f64(h_pt),
        pixel_width: width,
        pixel_height: height,
        page_count: 1,
        color_components: comps,
        bits_per_component: bpc,
        png_color_type: 0,
        jpeg_adobe_inverted_cmyk: adobe && comps == 4,
    })
}

#[derive(Clone)]
enum IndexedPdfObj<'a> {
    Body(std::borrow::Cow<'a, [u8]>),
    Stream { dict: &'a [u8], data: &'a [u8] },
}

impl<'a> IndexedPdfObj<'a> {
    #[inline]
    fn dict_or_body(&self) -> &[u8] {
        match self {
            Self::Body(b) => b.as_ref(),
            Self::Stream { dict, .. } => dict,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PdfScanTok<'a> {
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

fn next_pdf_scan_tok<'a>(bytes: &'a [u8], pos: &mut usize) -> Option<PdfScanTok<'a>> {
    skip_pdf_ws_and_comments(bytes, pos);
    if *pos >= bytes.len() {
        return None;
    }
    let start = *pos;
    match bytes[start] {
        b'<' if bytes.get(start + 1) == Some(&b'<') => {
            *pos += 2;
            Some(PdfScanTok::DictStart)
        }
        b'>' if bytes.get(start + 1) == Some(&b'>') => {
            *pos += 2;
            Some(PdfScanTok::DictEnd)
        }
        b'[' => {
            *pos += 1;
            Some(PdfScanTok::ArrStart)
        }
        b']' => {
            *pos += 1;
            Some(PdfScanTok::ArrEnd)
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
            Some(PdfScanTok::Raw(&bytes[start..*pos]))
        }
        b'<' => {
            *pos += 1;
            while *pos < bytes.len() && bytes[*pos] != b'>' {
                *pos += 1;
            }
            if *pos < bytes.len() {
                *pos += 1;
            }
            Some(PdfScanTok::Raw(&bytes[start..*pos]))
        }
        b'/' => {
            *pos += 1;
            while *pos < bytes.len() && !is_pdf_ws(bytes[*pos]) && !is_pdf_delim(bytes[*pos]) {
                *pos += 1;
            }
            Some(PdfScanTok::Name(&bytes[start..*pos]))
        }
        b')' | b'>' | b'{' | b'}' => {
            *pos += 1;
            Some(PdfScanTok::Raw(&bytes[start..*pos]))
        }
        _ => {
            while *pos < bytes.len() && !is_pdf_ws(bytes[*pos]) && !is_pdf_delim(bytes[*pos]) {
                *pos += 1;
            }
            Some(PdfScanTok::Atom(&bytes[start..*pos]))
        }
    }
}

fn parse_pdf_u32(s: &[u8]) -> Option<u32> {
    if s.is_empty() || s.len() > 10 || !s.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    core::str::from_utf8(s).ok()?.parse::<u32>().ok()
}

fn parse_pdf_u16(s: &[u8]) -> Option<u16> {
    if s.is_empty() || s.len() > 5 || !s.iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    core::str::from_utf8(s).ok()?.parse::<u16>().ok()
}

fn skip_pdf_scan_value(bytes: &[u8], pos: &mut usize) -> bool {
    let Some(tok) = next_pdf_scan_tok(bytes, pos) else {
        return false;
    };
    match tok {
        PdfScanTok::DictStart => {
            let mut depth = 1usize;
            while let Some(t) = next_pdf_scan_tok(bytes, pos) {
                match t {
                    PdfScanTok::DictStart => depth += 1,
                    PdfScanTok::DictEnd => {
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
        PdfScanTok::ArrStart => {
            let mut depth = 1usize;
            while let Some(t) = next_pdf_scan_tok(bytes, pos) {
                match t {
                    PdfScanTok::ArrStart => depth += 1,
                    PdfScanTok::ArrEnd => {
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
        PdfScanTok::Atom(a) if parse_pdf_u32(a).is_some() => {
            let save = *pos;
            if let (Some(PdfScanTok::Atom(g)), Some(PdfScanTok::Atom(b"R"))) =
                (next_pdf_scan_tok(bytes, pos), next_pdf_scan_tok(bytes, pos))
            {
                if parse_pdf_u16(g).is_some() {
                    return true;
                }
            }
            *pos = save;
            true
        }
        _ => true,
    }
}

fn extract_pdf_scan_dict_entry<'a>(dict_bytes: &'a [u8], want_key: &[u8]) -> Option<&'a [u8]> {
    let mut pos = 0usize;
    let PdfScanTok::DictStart = next_pdf_scan_tok(dict_bytes, &mut pos)? else {
        return None;
    };
    loop {
        let tok = next_pdf_scan_tok(dict_bytes, &mut pos)?;
        match tok {
            PdfScanTok::DictEnd => return None,
            PdfScanTok::Name(k) => {
                skip_pdf_ws_and_comments(dict_bytes, &mut pos);
                let val_start = pos;
                if !skip_pdf_scan_value(dict_bytes, &mut pos) {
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

fn parse_pdf_indirect_ref(val: &[u8]) -> Option<u32> {
    let mut pos = 0usize;
    let PdfScanTok::Atom(id_s) = next_pdf_scan_tok(val, &mut pos)? else {
        return None;
    };
    let PdfScanTok::Atom(gen_s) = next_pdf_scan_tok(val, &mut pos)? else {
        return None;
    };
    let PdfScanTok::Atom(b"R") = next_pdf_scan_tok(val, &mut pos)? else {
        return None;
    };
    if next_pdf_scan_tok(val, &mut pos).is_some() {
        return None;
    }
    let _ = parse_pdf_u16(gen_s)?;
    parse_pdf_u32(id_s)
}

fn parse_pdf_ref_array(val: &[u8]) -> Vec<u32> {
    let mut pos = 0usize;
    let mut out = Vec::new();
    let Some(PdfScanTok::ArrStart) = next_pdf_scan_tok(val, &mut pos) else {
        return out;
    };
    while let Some(tok) = next_pdf_scan_tok(val, &mut pos) {
        match tok {
            PdfScanTok::ArrEnd => break,
            PdfScanTok::Atom(id_s) => {
                if let Some(id) = parse_pdf_u32(id_s) {
                    let save = pos;
                    if let (Some(PdfScanTok::Atom(g)), Some(PdfScanTok::Atom(b"R"))) =
                        (next_pdf_scan_tok(val, &mut pos), next_pdf_scan_tok(val, &mut pos))
                    {
                        if parse_pdf_u16(g).is_some() {
                            out.push(id);
                            continue;
                        }
                    }
                    pos = save;
                }
            }
            _ => {}
        }
    }
    out
}

fn parse_pdf_box_array_slice(val: &[u8]) -> Option<[f64; 4]> {
    let mut pos = 0usize;
    let PdfScanTok::ArrStart = next_pdf_scan_tok(val, &mut pos)? else {
        return None;
    };
    let mut nums = [0.0f64; 4];
    let mut count = 0usize;
    while let Some(tok) = next_pdf_scan_tok(val, &mut pos) {
        match tok {
            PdfScanTok::ArrEnd => break,
            PdfScanTok::Atom(a) => {
                let v = core::str::from_utf8(a).ok()?.parse::<f64>().ok()?;
                if !v.is_finite() {
                    return None;
                }
                if count < 4 {
                    nums[count] = v;
                    count += 1;
                }
            }
            _ => return None,
        }
    }
    if count == 4 {
        Some([
            nums[0].min(nums[2]),
            nums[1].min(nums[3]),
            nums[0].max(nums[2]),
            nums[1].max(nums[3]),
        ])
    } else {
        None
    }
}

fn trim_pdf_ws_slice(mut s: &[u8]) -> &[u8] {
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

fn index_pdf_objects_borrowed<'a>(
    bytes: &'a [u8],
) -> std::collections::HashMap<u32, IndexedPdfObj<'a>> {
    use std::borrow::Cow;
    use std::collections::HashMap;

    let mut objs: HashMap<u32, IndexedPdfObj<'a>> = HashMap::new();
    let mut obj_streams: Vec<(u32, &'a [u8], &'a [u8])> = Vec::new();
    let mut indirect_len_streams: Vec<(u32, &'a [u8], usize, u32)> = Vec::new();
    let mut pos = 0usize;
    let mut prev2: Option<&'a [u8]> = None;
    let mut prev1: Option<&'a [u8]> = None;

    while let Some(tok) = next_pdf_scan_tok(bytes, &mut pos) {
        if tok == PdfScanTok::Atom(b"obj") {
            if let (Some(id_s), Some(gen_s)) = (prev2, prev1) {
                if let (Some(id), Some(_)) = (parse_pdf_u32(id_s), parse_pdf_u16(gen_s)) {
                    skip_pdf_ws_and_comments(bytes, &mut pos);
                    let body_start = pos;
                    if skip_pdf_scan_value(bytes, &mut pos) {
                        let val_end = pos;
                        let after_val = pos;
                        match next_pdf_scan_tok(bytes, &mut pos) {
                            Some(PdfScanTok::Atom(b"stream")) => {
                                let dict = trim_pdf_ws_slice(&bytes[body_start..val_end]);
                                let mut s_start = pos;
                                if bytes.get(s_start) == Some(&b'\r')
                                    && bytes.get(s_start + 1) == Some(&b'\n')
                                {
                                    s_start += 2;
                                } else if matches!(bytes.get(s_start), Some(b'\n' | b'\r')) {
                                    s_start += 1;
                                }
                                let len_entry =
                                    extract_pdf_scan_dict_entry(dict, b"/Length").map(trim_pdf_ws_slice);
                                let direct_len = len_entry
                                    .and_then(parse_pdf_u32)
                                    .map(|n| n as usize);
                                let indirect_len_id = if direct_len.is_none() {
                                    len_entry.and_then(parse_pdf_indirect_ref)
                                } else {
                                    None
                                };
                                let (s_end, next_pos) = if let Some(len) = direct_len.filter(|&l| {
                                    s_start.checked_add(l).is_some_and(|end| {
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
                                } else if let Some(rel) = find_subslice(&bytes[s_start..], b"endstream") {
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
                                let data = &bytes[s_start..s_end];
                                pos = next_pos;
                                let save_end = pos;
                                if next_pdf_scan_tok(bytes, &mut pos) != Some(PdfScanTok::Atom(b"endobj")) {
                                    pos = save_end;
                                }
                                if let Some(len_oid) = indirect_len_id {
                                    indirect_len_streams.push((id, dict, s_start, len_oid));
                                }
                                if extract_pdf_scan_dict_entry(dict, b"/Type")
                                    .map(trim_pdf_ws_slice)
                                    == Some(b"/ObjStm")
                                {
                                    obj_streams.push((id, dict, data));
                                }
                                objs.insert(id, IndexedPdfObj::Stream { dict, data });
                                prev2 = None;
                                prev1 = None;
                                continue;
                            }
                            Some(PdfScanTok::Atom(b"endobj")) => {
                                let body = trim_pdf_ws_slice(&bytes[body_start..val_end]);
                                objs.insert(id, IndexedPdfObj::Body(Cow::Borrowed(body)));
                                prev2 = None;
                                prev1 = None;
                                continue;
                            }
                            _ => {
                                pos = after_val;
                                let body = trim_pdf_ws_slice(&bytes[body_start..val_end]);
                                objs.insert(id, IndexedPdfObj::Body(Cow::Borrowed(body)));
                            }
                        }
                    }
                }
            }
        }
        prev2 = prev1;
        prev1 = match tok {
            PdfScanTok::Atom(a) => Some(a),
            _ => None,
        };
    }

    // Resolve indirect `/Length <id> <gen> R` stream lengths (e.g. Cairo / Inkscape / Ghostscript
    // PDFs where the final byte of a zlib Adler-32 checksum may be `0x0D` before `\nendstream`).
    for (sid, dict, s_start, len_oid) in indirect_len_streams {
        let Some(IndexedPdfObj::Body(len_body)) = objs.get(&len_oid) else {
            continue;
        };
        let Some(len) = parse_pdf_u32(trim_pdf_ws_slice(len_body)).map(|n| n as usize) else {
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
        let exact_data = &bytes[s_start..end];
        objs.insert(sid, IndexedPdfObj::Stream { dict, data: exact_data });
        for (os_id, _, os_data) in &mut obj_streams {
            if *os_id == sid {
                *os_data = exact_data;
            }
        }
    }

    // Unpack PDF 1.5+ `/Type /ObjStm` compressed object streams (bounded to <= 32 MiB total).
    let mut unpacked_budget = 32usize << 20;
    for (_, dict, raw) in obj_streams {
        if unpacked_budget == 0 {
            break;
        }
        let Some(n_objs) = extract_pdf_scan_dict_entry(dict, b"/N")
            .and_then(|v| parse_pdf_u32(trim_pdf_ws_slice(v)))
            .map(|n| n as usize)
        else {
            continue;
        };
        let Some(first_off) = extract_pdf_scan_dict_entry(dict, b"/First")
            .and_then(|v| parse_pdf_u32(trim_pdf_ws_slice(v)))
            .map(|n| n as usize)
        else {
            continue;
        };
        let is_flate = extract_pdf_scan_dict_entry(dict, b"/Filter")
            .is_some_and(|f| find_subslice(f, b"/FlateDecode").is_some());
        let decoded_buf;
        let unpacked: &[u8] = if is_flate {
            let cap = unpacked_budget.min(16 << 20);
            let Ok(dec) = crate::zlib::zlib_decompress_limited(raw, cap) else {
                continue;
            };
            unpacked_budget = unpacked_budget.saturating_sub(dec.len());
            decoded_buf = dec;
            &decoded_buf
        } else {
            raw
        };
        if first_off > unpacked.len() || n_objs > 8192 {
            continue;
        }
        let mut hpos = 0usize;
        let mut pairs: Vec<(u32, usize)> = Vec::with_capacity(n_objs.min(256));
        for _ in 0..n_objs {
            let Some(PdfScanTok::Atom(id_s)) = next_pdf_scan_tok(&unpacked[..first_off], &mut hpos)
            else {
                break;
            };
            let Some(PdfScanTok::Atom(off_s)) = next_pdf_scan_tok(&unpacked[..first_off], &mut hpos)
            else {
                break;
            };
            let (Some(oid), Some(rel)) = (parse_pdf_u32(id_s), parse_pdf_u32(off_s)) else {
                break;
            };
            let Some(abs) = first_off
                .checked_add(rel as usize)
                .filter(|&a| a <= unpacked.len())
            else {
                break;
            };
            pairs.push((oid, abs));
        }
        for (i, &(oid, start)) in pairs.iter().enumerate() {
            if objs.contains_key(&oid) {
                continue;
            }
            let end = pairs
                .get(i + 1)
                .map_or(unpacked.len(), |&(_, next_s)| next_s.max(start));
            let slice = trim_pdf_ws_slice(&unpacked[start..end]);
            if !slice.is_empty() {
                objs.insert(oid, IndexedPdfObj::Body(Cow::Owned(slice.to_vec())));
            }
        }
    }

    objs
}

fn collect_pdf_leaf_pages(objs: &std::collections::HashMap<u32, IndexedPdfObj<'_>>) -> Vec<u32> {
    use std::collections::HashSet;

    let mut sorted_ids: Vec<u32> = objs.keys().copied().collect();
    sorted_ids.sort_unstable();

    let catalog_pages = sorted_ids.iter().find_map(|&id| {
        let d = objs.get(&id)?.dict_or_body();
        if extract_pdf_scan_dict_entry(d, b"/Type").map(trim_pdf_ws_slice) == Some(b"/Catalog") {
            extract_pdf_scan_dict_entry(d, b"/Pages")
                .map(trim_pdf_ws_slice)
                .and_then(parse_pdf_indirect_ref)
        } else {
            None
        }
    });

    let root_pages = catalog_pages.or_else(|| {
        sorted_ids.iter().copied().find(|&id| {
            let Some(o) = objs.get(&id) else { return false };
            let d = o.dict_or_body();
            extract_pdf_scan_dict_entry(d, b"/Type").map(trim_pdf_ws_slice) == Some(b"/Pages")
                && extract_pdf_scan_dict_entry(d, b"/Parent").is_none()
        })
    });

    let mut leaves = Vec::new();
    if let Some(root_id) = root_pages {
        let mut visited: HashSet<u32> = HashSet::new();
        let mut stack: Vec<u32> = vec![root_id];
        while let Some(nid) = stack.pop() {
            if leaves.len() >= 4096 || !visited.insert(nid) {
                continue;
            }
            let Some(obj) = objs.get(&nid) else { continue };
            let d = obj.dict_or_body();
            let ty = extract_pdf_scan_dict_entry(d, b"/Type").map(trim_pdf_ws_slice);
            if ty == Some(b"/Page") {
                leaves.push(nid);
            } else if let Some(kids_raw) = extract_pdf_scan_dict_entry(d, b"/Kids") {
                let trimmed = trim_pdf_ws_slice(kids_raw);
                let kids = if let Some(arr_id) = parse_pdf_indirect_ref(trimmed) {
                    objs.get(&arr_id)
                        .map(|o| parse_pdf_ref_array(o.dict_or_body()))
                        .unwrap_or_default()
                } else {
                    parse_pdf_ref_array(trimmed)
                };
                for kid in kids.into_iter().rev() {
                    stack.push(kid);
                }
            }
        }
    }

    if leaves.is_empty() {
        for id in sorted_ids {
            if let Some(obj) = objs.get(&id) {
                if extract_pdf_scan_dict_entry(obj.dict_or_body(), b"/Type")
                    .map(trim_pdf_ws_slice)
                    == Some(b"/Page")
                {
                    leaves.push(id);
                }
            }
        }
    }

    leaves
}

fn resolve_pdf_box_entry(
    objs: &std::collections::HashMap<u32, IndexedPdfObj<'_>>,
    dict: &[u8],
    key: &[u8],
) -> Option<[f64; 4]> {
    let raw = trim_pdf_ws_slice(extract_pdf_scan_dict_entry(dict, key)?);
    if let Some(ref_id) = parse_pdf_indirect_ref(raw) {
        parse_pdf_box_array_slice(objs.get(&ref_id)?.dict_or_body())
    } else {
        parse_pdf_box_array_slice(raw)
    }
}

fn resolve_pdf_page_bbox(
    objs: &std::collections::HashMap<u32, IndexedPdfObj<'_>>,
    page_id: u32,
) -> Option<[f64; 4]> {
    let mut cur_id = Some(page_id);
    let mut crop_box: Option<([f64; 4], usize)> = None;
    let mut media_box: Option<([f64; 4], usize)> = None;
    for depth in 0..8 {
        let Some(cid) = cur_id else { break };
        let Some(obj) = objs.get(&cid) else { break };
        let dict = obj.dict_or_body();
        if crop_box.is_none() {
            if let Some(cb) = resolve_pdf_box_entry(objs, dict, b"/CropBox") {
                crop_box = Some((cb, depth));
            }
        }
        if media_box.is_none() {
            if let Some(mb) = resolve_pdf_box_entry(objs, dict, b"/MediaBox") {
                media_box = Some((mb, depth));
            }
        }
        if crop_box.is_some() && media_box.is_some() {
            break;
        }
        cur_id = extract_pdf_scan_dict_entry(dict, b"/Parent")
            .map(trim_pdf_ws_slice)
            .and_then(parse_pdf_indirect_ref);
    }
    match (crop_box, media_box) {
        (Some((cb, cb_d)), Some((mb, mb_d))) => {
            if cb_d <= mb_d {
                Some(cb)
            } else {
                // Child `/Page` overrode `/MediaBox` while `/CropBox` was on an ancestor `/Pages`:
                // intersect if overlapping, else use child's `/MediaBox`.
                let ix0 = cb[0].max(mb[0]);
                let iy0 = cb[1].max(mb[1]);
                let ix1 = cb[2].min(mb[2]);
                let iy1 = cb[3].min(mb[3]);
                if ix1 > ix0 && iy1 > iy0 {
                    Some([ix0, iy0, ix1, iy1])
                } else {
                    Some(mb)
                }
            }
        }
        (Some((cb, _)), None) => Some(cb),
        (None, Some((mb, _))) => Some(mb),
        (None, None) => None,
    }
}

fn resolve_pdf_page_rotate(
    objs: &std::collections::HashMap<u32, IndexedPdfObj<'_>>,
    page_id: u32,
) -> i32 {
    let mut cur_id = Some(page_id);
    for _ in 0..8 {
        let Some(cid) = cur_id else { break };
        let Some(obj) = objs.get(&cid) else { break };
        let dict = obj.dict_or_body();
        if let Some(raw_rot) = extract_pdf_scan_dict_entry(dict, b"/Rotate") {
            let s = core::str::from_utf8(trim_pdf_ws_slice(raw_rot)).unwrap_or("");
            let tok = s.split_ascii_whitespace().next().unwrap_or("");
            if let Ok(deg) = tok.parse::<i32>() {
                return deg.rem_euclid(360);
            }
        }
        cur_id = extract_pdf_scan_dict_entry(dict, b"/Parent")
            .map(trim_pdf_ws_slice)
            .and_then(parse_pdf_indirect_ref);
    }
    0
}

fn apply_pdf_page_rotation(
    bbox_bp: [f64; 4],
    content_stream: Vec<u8>,
    rot_deg: i32,
) -> ([f64; 4], Vec<u8>) {
    let rot = rot_deg.rem_euclid(360);
    if !matches!(rot, 90 | 180 | 270) {
        return (bbox_bp, content_stream);
    }
    let [x0, y0, x1, y1] = bbox_bp;
    let w = (x1 - x0).abs().max(1.0);
    let h = (y1 - y0).abs().max(1.0);
    let (new_bbox, prefix) = match rot {
        90 => ([0.0, 0.0, h, w], format!("q 0 -1 1 0 {:.4} {:.4} cm\n", -y0, x1)),
        180 => ([0.0, 0.0, w, h], format!("q -1 0 0 -1 {:.4} {:.4} cm\n", x1, y1)),
        270 => ([0.0, 0.0, h, w], format!("q 0 1 -1 0 {:.4} {:.4} cm\n", y1, -x0)),
        _ => unreachable!(),
    };
    let mut wrapped = Vec::with_capacity(prefix.len() + content_stream.len() + 4);
    wrapped.extend_from_slice(prefix.as_bytes());
    wrapped.extend_from_slice(&content_stream);
    wrapped.extend_from_slice(b"\nQ");
    (new_bbox, wrapped)
}

fn parse_pdf_metadata(bytes: &[u8], page_num: u32) -> Option<GraphicMetadata> {
    let objs = index_pdf_objects_borrowed(bytes);
    let leaves = collect_pdf_leaf_pages(&objs);
    let target_page = if leaves.is_empty() {
        None
    } else {
        let idx = (page_num.saturating_sub(1) as usize).min(leaves.len() - 1);
        Some(leaves[idx])
    };

    let bbox = target_page
        .and_then(|pid| resolve_pdf_page_bbox(&objs, pid))
        .or_else(|| parse_pdf_box_bytes(bytes, b"/CropBox"))
        .or_else(|| parse_pdf_box_bytes(bytes, b"/MediaBox"))
        .or_else(|| parse_pdf_box_bytes(bytes, b"/BBox"))
        .unwrap_or([0.0, 0.0, 432.0, 288.0]);
    let rot = target_page.map_or(0, |pid| resolve_pdf_page_rotate(&objs, pid));
    let raw_w_bp = (bbox[2] - bbox[0]).abs().max(1.0);
    let raw_h_bp = (bbox[3] - bbox[1]).abs().max(1.0);
    let (w_bp, h_bp) = if matches!(rot, 90 | 270) {
        (raw_h_bp, raw_w_bp)
    } else {
        (raw_w_bp, raw_h_bp)
    };
    // 1 PDF bp = 72.27 / 72.0 TeX pt
    let w_pt = w_bp * (72.27 / 72.0);
    let h_pt = h_bp * (72.27 / 72.0);
    let pages = (leaves.len() as u32).max(1);

    Some(GraphicMetadata {
        format: GraphicFormat::Pdf,
        natural_width: Scaled::from_pt_f64(w_pt),
        natural_height: Scaled::from_pt_f64(h_pt),
        pixel_width: w_bp.round() as u32,
        pixel_height: h_bp.round() as u32,
        page_count: pages,
        color_components: 3,
        bits_per_component: 8,
        png_color_type: 0,
        jpeg_adobe_inverted_cmyk: false,
    })
}

fn parse_pdf_box_bytes(bytes: &[u8], key: &[u8]) -> Option<[f64; 4]> {
    let idx = find_subslice(bytes, key)?;
    let after = &bytes[idx + key.len()..];
    let open = after.iter().position(|&b| b == b'[')?;
    let close = after[open + 1..].iter().position(|&b| b == b']')?;
    let body = core::str::from_utf8(&after[open + 1..open + 1 + close]).ok()?;
    let mut nums = [0.0f64; 4];
    let mut count = 0usize;
    for tok in body.split_ascii_whitespace() {
        if let Ok(v) = tok.parse::<f64>() {
            nums[count] = v;
            count += 1;
            if count == 4 {
                return Some([
                    nums[0].min(nums[2]),
                    nums[1].min(nums[3]),
                    nums[0].max(nums[2]),
                    nums[1].max(nums[3]),
                ]);
            }
        }
    }
    None
}

fn decode_pdf_stream_obj(dict: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let is_flate = extract_pdf_scan_dict_entry(dict, b"/Filter")
        .is_some_and(|f| find_subslice(f, b"/FlateDecode").is_some());
    if is_flate {
        crate::zlib::zlib_decompress_limited(data, 64 << 20).ok()
    } else {
        Some(data.to_vec())
    }
}

/// Extract the first vector page stream and `/MediaBox` of a standalone `.pdf` plot so it can be
/// embedded as a native PDF 1.7 `/Subtype /Form` XObject (`\includegraphics{plot.pdf}`).
pub fn extract_pdf_page_form(bytes: &[u8]) -> Option<ExtractedPdfForm> {
    extract_pdf_page_form_num(bytes, 1)
}

/// Extract the 1-based `page_num` page stream and `/CropBox` / `/MediaBox` of a `.pdf` figure,
/// unpacking PDF 1.5 `/ObjStm` page trees and multi-stream `/Contents` arrays when present.
pub fn extract_pdf_page_form_num(bytes: &[u8], page_num: u32) -> Option<ExtractedPdfForm> {
    let objs = index_pdf_objects_borrowed(bytes);
    let leaves = collect_pdf_leaf_pages(&objs);
    let target_page = if leaves.is_empty() {
        None
    } else {
        let idx = (page_num.saturating_sub(1) as usize).min(leaves.len() - 1);
        Some(leaves[idx])
    };

    let bbox_bp = target_page
        .and_then(|pid| resolve_pdf_page_bbox(&objs, pid))
        .or_else(|| parse_pdf_box_bytes(bytes, b"/CropBox"))
        .or_else(|| parse_pdf_box_bytes(bytes, b"/MediaBox"))
        .or_else(|| parse_pdf_box_bytes(bytes, b"/BBox"))
        .unwrap_or([0.0, 0.0, 432.0, 288.0]);

    let rot = target_page.map_or(0, |pid| resolve_pdf_page_rotate(&objs, pid));

    if let Some(pid) = target_page {
        if let Some(page_obj) = objs.get(&pid) {
            if let Some(contents_raw) =
                extract_pdf_scan_dict_entry(page_obj.dict_or_body(), b"/Contents")
            {
                let trimmed = trim_pdf_ws_slice(contents_raw);
                let stream_ids: Vec<u32> = if let Some(cid) = parse_pdf_indirect_ref(trimmed) {
                    match objs.get(&cid) {
                        Some(IndexedPdfObj::Stream { .. }) => vec![cid],
                        Some(IndexedPdfObj::Body(b)) => parse_pdf_ref_array(b),
                        None => Vec::new(),
                    }
                } else {
                    parse_pdf_ref_array(trimmed)
                };
                if !stream_ids.is_empty() {
                    let mut combined = Vec::new();
                    for sid in stream_ids {
                        if let Some(IndexedPdfObj::Stream { dict, data }) = objs.get(&sid) {
                            let part = decode_pdf_stream_obj(dict, data)?;
                            if !combined.is_empty() && combined.last() != Some(&b'\n') {
                                combined.push(b'\n');
                            }
                            combined.extend_from_slice(&part);
                        }
                    }
                    let (eff_bbox, eff_stream) = apply_pdf_page_rotation(bbox_bp, combined, rot);
                    return Some(ExtractedPdfForm {
                        bbox_bp: eff_bbox,
                        content_stream: eff_stream,
                        page_obj_id: Some(pid),
                    });
                }
            }
        }
    }

    // Fallback for bare PDF fragments without a `/Page` `/Contents` entry: pick the first
    // non-font, non-metadata, non-xref, non-ObjStm stream in object-id order.
    let mut sorted_ids: Vec<u32> = objs.keys().copied().collect();
    sorted_ids.sort_unstable();
    for oid in sorted_ids {
        if let Some(IndexedPdfObj::Stream { dict, data }) = objs.get(&oid) {
            let ty = extract_pdf_scan_dict_entry(dict, b"/Type").map(trim_pdf_ws_slice);
            let sub = extract_pdf_scan_dict_entry(dict, b"/Subtype").map(trim_pdf_ws_slice);
            if matches!(ty, Some(b"/Metadata" | b"/XRef" | b"/ObjStm"))
                || matches!(sub, Some(b"/Type1" | b"/Type1C" | b"/CIDFontType0C" | b"/Image"))
                || extract_pdf_scan_dict_entry(dict, b"/Length1").is_some()
            {
                continue;
            }
            if let Some(decoded) = decode_pdf_stream_obj(dict, data) {
                let (eff_bbox, eff_stream) = apply_pdf_page_rotation(bbox_bp, decoded, rot);
                return Some(ExtractedPdfForm {
                    bbox_bp: eff_bbox,
                    content_stream: eff_stream,
                    page_obj_id: target_page,
                });
            }
        }
    }

    None
}

#[inline]
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    let (&first, rest) = needle.split_first()?;
    if haystack.len() < needle.len() {
        return None;
    }
    let end = haystack.len() - needle.len() + 1;
    let mut pos = 0;
    while let Some(rel) = haystack[pos..end].iter().position(|&b| b == first) {
        let idx = pos + rel;
        if &haystack[idx + 1..idx + needle.len()] == rest {
            return Some(idx);
        }
        pos = idx + 1;
    }
    None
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

pub use crate::zlib::{zlib_decompress, zlib_wrap_stored};

#[cfg(test)]
mod tests {
    use super::*;

    use crate::zlib::{crc32, zlib_compress};

    fn push_chunk(buf: &mut Vec<u8>, ctype: &[u8; 4], data: &[u8]) {
        buf.extend_from_slice(&(data.len() as u32).to_be_bytes());
        buf.extend_from_slice(ctype);
        buf.extend_from_slice(data);
        let mut td = ctype.to_vec();
        td.extend_from_slice(data);
        buf.extend_from_slice(&crc32(&td).to_be_bytes());
    }

    fn ihdr(w: u32, h: u32, bd: u8, ct: u8, interlace: u8) -> Vec<u8> {
        let mut v = w.to_be_bytes().to_vec();
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[bd, ct, 0, 0, interlace]);
        v
    }

    /// Encode packed sample rows as a PNG (filter 0 rows, optional Adam7) with extra chunks
    /// (e.g. PLTE, tRNS) placed before IDAT. The Adam7 split here is a direct transcription
    /// of the PNG specification, independent of the decoder's scatter code.
    fn make_png(
        w: u32,
        h: u32,
        bd: u8,
        ct: u8,
        adam7: bool,
        pixels: &[u8],
        extra: &[(&[u8; 4], Vec<u8>)],
    ) -> Vec<u8> {
        let channels = match ct {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        };
        let bits = channels * bd as usize;
        let rb = |pw: usize| (pw * bits).div_ceil(8);
        let get = |x: usize, y: usize| -> Vec<u8> {
            let row = &pixels[y * rb(w as usize)..];
            if bits >= 8 {
                row[x * bits / 8..(x + 1) * bits / 8].to_vec()
            } else {
                let b = x * bits;
                vec![(row[b / 8] >> (8 - bits - b % 8)) & ((1 << bits) - 1)]
            }
        };
        let mut raw = Vec::new();
        let passes: Vec<(usize, usize, usize, usize)> = if adam7 {
            vec![
                (0, 0, 8, 8),
                (4, 0, 8, 8),
                (0, 4, 4, 8),
                (2, 0, 4, 4),
                (0, 2, 2, 4),
                (1, 0, 2, 2),
                (0, 1, 1, 2),
            ]
        } else {
            vec![(0, 0, 1, 1)]
        };
        for (x0, y0, dx, dy) in passes {
            let xs: Vec<usize> = (x0..w as usize).step_by(dx).collect();
            if xs.is_empty() {
                continue;
            }
            for y in (y0..h as usize).step_by(dy) {
                raw.push(0);
                let mut row = vec![0u8; rb(xs.len())];
                for (i, &x) in xs.iter().enumerate() {
                    let px = get(x, y);
                    if bits >= 8 {
                        row[i * bits / 8..(i + 1) * bits / 8].copy_from_slice(&px);
                    } else {
                        let b = i * bits;
                        row[b / 8] |= px[0] << (8 - bits - b % 8);
                    }
                }
                raw.extend_from_slice(&row);
            }
        }
        let mut png = PNG_SIGNATURE.to_vec();
        push_chunk(&mut png, b"IHDR", &ihdr(w, h, bd, ct, adam7 as u8));
        for (kind, data) in extra {
            push_chunk(&mut png, kind, data);
        }
        push_chunk(&mut png, b"IDAT", &zlib_compress(&raw));
        push_chunk(&mut png, b"IEND", &[]);
        png
    }

    /// Deterministic pseudo-random samples for a `w`x`h` image.
    fn test_pixels(w: u32, h: u32, bd: u8, ct: u8) -> Vec<u8> {
        let channels = match ct {
            2 => 3,
            4 => 2,
            6 => 4,
            _ => 1,
        };
        let rb = (w as usize * channels * bd as usize).div_ceil(8);
        let mut s = 0x2545_f491_4f6c_dd1du64
            ^ ((w as u64) << 32 | h as u64)
            ^ ((bd as u64) << 8 | ct as u64);
        let mut v = vec![0u8; rb * h as usize];
        for (i, b) in v.iter_mut().enumerate() {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            // Mix smooth gradients with noise so filters and matches both get used.
            *b = if i % 3 == 0 {
                (s >> 24) as u8
            } else {
                (i / 7) as u8
            };
        }
        if bd < 8 {
            // Clear the padding bits at the end of every row, as an encoder would.
            let used = w as usize * channels * bd as usize;
            if !used.is_multiple_of(8) {
                let keep = 0xffu8 << (8 - used % 8);
                for row in v.chunks_exact_mut(rb) {
                    row[rb - 1] &= keep;
                }
            }
        }
        v
    }

    /// Undo `/Predictor 15` filtering of a re-encoded stream.
    fn unpredict(img: &PdfImageData, w: u32, h: u32) -> Vec<u8> {
        let raw = zlib_decompress(&img.zlib).expect("valid zlib");
        let bits = img.colors as usize * img.bits_per_component as usize;
        let rb = (w as usize * bits).div_ceil(8);
        let bpp = (bits / 8).max(1);
        assert!(img.png_predictor);
        assert_eq!(raw.len(), h as usize * (rb + 1));
        let mut out = Vec::new();
        let mut prev = vec![0u8; rb];
        for row in raw.chunks_exact(rb + 1) {
            let mut cur = row[1..].to_vec();
            unfilter_row(row[0], &mut cur, &prev, bpp).unwrap();
            out.extend_from_slice(&cur);
            prev = cur;
        }
        out
    }

    #[test]
    fn zlib_roundtrip_and_png_rgba_inspection() {
        let payload = b"Ferritex Milestone 4 pure-Rust zlib & PNG RGBA verification!";
        let wrapped = zlib_wrap_stored(payload);
        let unpacked = zlib_decompress(&wrapped).expect("decompress stored zlib");
        assert_eq!(unpacked, payload);

        // 2x2 RGBA PNG
        let pixels = [
            255, 0, 0, 200, 0, 255, 0, 128, 0, 0, 255, 255, 255, 255, 0, 64,
        ];
        let png = make_png(2, 2, 8, 6, false, &pixels, &[]);
        let meta = inspect_graphic_bytes(&png).expect("inspect PNG");
        assert_eq!(meta.format, GraphicFormat::Png);
        assert_eq!(meta.pixel_width, 2);
        assert_eq!(meta.pixel_height, 2);
        assert_eq!(meta.png_color_type, 6);

        let decoded = decode_png_for_pdf(&png).expect("decode PNG");
        assert_eq!(decoded.color.colors, 3);
        let smask = decoded.smask.as_ref().expect("alpha becomes an SMask");
        assert_eq!(unpredict(smask, 2, 2), vec![200, 128, 255, 64]);
        assert_eq!(
            unpredict(&decoded.color, 2, 2),
            vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 0]
        );
    }

    #[test]
    fn png_all_depths_and_adam7_decode_to_the_same_pixels() {
        let shapes = [(1u32, 1u32), (3, 2), (9, 9), (17, 5), (33, 31)];
        let types: [(u8, &[u8]); 5] = [
            (0, &[1, 2, 4, 8, 16]),
            (2, &[8, 16]),
            (3, &[1, 2, 4, 8]),
            (4, &[8, 16]),
            (6, &[8, 16]),
        ];
        for &(w, h) in &shapes {
            for &(ct, depths) in &types {
                for &bd in depths {
                    let pixels = test_pixels(w, h, bd, ct);
                    let extra: Vec<(&[u8; 4], Vec<u8>)> = if ct == 3 {
                        vec![(b"PLTE", (0..3 << bd).map(|i| (i * 37) as u8).collect())]
                    } else {
                        Vec::new()
                    };
                    for adam7 in [false, true] {
                        let png = make_png(w, h, bd, ct, adam7, &pixels, &extra);
                        let parsed = parse_png(&png, true).unwrap();
                        let got = png_decode_pixels(&parsed).unwrap();
                        assert_eq!(got, pixels, "{w}x{h} ct {ct} bd {bd} adam7 {adam7}");
                        let d = decode_png_for_pdf(&png).unwrap();
                        assert_eq!(d.interlaced, adam7);
                        if ct == 4 || ct == 6 {
                            let colors = if ct == 6 { 3 } else { 1 };
                            let s = bd as usize / 8;
                            let mut color = Vec::new();
                            let mut alpha = Vec::new();
                            for p in pixels.chunks_exact((colors + 1) * s) {
                                color.extend_from_slice(&p[..colors * s]);
                                alpha.extend_from_slice(&p[colors * s..]);
                            }
                            assert_eq!(unpredict(&d.color, w, h), color);
                            let smask = d.smask.as_ref().unwrap();
                            assert_eq!(smask.bits_per_component, bd);
                            assert_eq!(unpredict(smask, w, h), alpha);
                        } else if adam7 {
                            assert_eq!(unpredict(&d.color, w, h), pixels);
                        } else {
                            // Non-interlaced images keep their IDAT stream.
                            assert_eq!(
                                zlib_decompress(&d.color.zlib).unwrap().len(),
                                h as usize * (1 + pixels.len() / h as usize)
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn png_transparency_becomes_masks() {
        // Palette with tRNS -> 8-bit SMask with the per-index alpha.
        let pixels = vec![0b0001_1011, 0b1110_0100]; // 4 pixels of 2 bits per row, 2 rows
        let plte: Vec<u8> = (0..12).collect();
        let png = make_png(
            4,
            2,
            2,
            3,
            false,
            &pixels,
            &[(b"PLTE", plte), (b"tRNS", vec![0, 85, 170])],
        );
        let d = decode_png_for_pdf(&png).unwrap();
        assert!(d.palette.is_some());
        let smask = d.smask.as_ref().expect("palette tRNS SMask");
        assert_eq!(
            unpredict(smask, 4, 2),
            vec![0, 85, 170, 255, 255, 170, 85, 0]
        );

        // RGB (8 and 16 bit) with tRNS -> SMask that is 0 exactly on the key color, while
        // the color data stays the original IDAT stream.
        let mut rgb = test_pixels(5, 4, 8, 2);
        rgb[3..6].copy_from_slice(&[255, 0, 7]);
        let png = make_png(
            5,
            4,
            8,
            2,
            false,
            &rgb,
            &[(b"tRNS", vec![0, 255, 0, 0, 0, 7])],
        );
        let d = decode_png_for_pdf(&png).unwrap();
        let alpha = unpredict(d.smask.as_ref().unwrap(), 5, 4);
        assert_eq!(alpha[..3], [255, 0, 255]);
        assert_eq!(alpha.iter().filter(|&&a| a == 0).count(), 1);
        let mut rgb16 = test_pixels(3, 2, 16, 2);
        rgb16[6..12].copy_from_slice(&[0xff, 0xff, 0, 0, 0x12, 0x34]);
        let png = make_png(
            3,
            2,
            16,
            2,
            true,
            &rgb16,
            &[(b"tRNS", vec![0xff, 0xff, 0, 0, 0x12, 0x34])],
        );
        let alpha = unpredict(
            decode_png_for_pdf(&png).unwrap().smask.as_ref().unwrap(),
            3,
            2,
        );
        assert_eq!(alpha, vec![255, 0, 255, 255, 255, 255]);

        // 4-bit gray with tRNS: the key is compared within the 4-bit sample range.
        let g = vec![0x90, 0x09, 0x99];
        let png = make_png(6, 1, 4, 0, true, &g, &[(b"tRNS", vec![0xff, 0x09])]);
        let alpha = unpredict(
            decode_png_for_pdf(&png).unwrap().smask.as_ref().unwrap(),
            6,
            1,
        );
        assert_eq!(alpha, vec![0, 255, 255, 0, 0, 0]);
    }

    // Reviewer reproducers: `bomb_rgba_1x1.png` (2 MB file, 2 GB RSS), `evil_chunklen.png`
    // (wrapped `saturating_add(len) + 4` on wasm32), corrupted and truncated streams.
    #[test]
    fn hostile_pngs_are_refused() {
        let bomb_idat = zlib_compress(&vec![0u8; 16 << 20]);
        let mut bomb = PNG_SIGNATURE.to_vec();
        push_chunk(&mut bomb, b"IHDR", &ihdr(1, 1, 8, 6, 0));
        push_chunk(&mut bomb, b"IDAT", &bomb_idat);
        push_chunk(&mut bomb, b"IEND", &[]);
        let e = decode_png_for_pdf(&bomb).unwrap_err();
        assert!(e.contains("limit"), "{e}");

        // A little surplus image data is ignored (libpng only warns), as pdflatex does.
        let mut surplus = PNG_SIGNATURE.to_vec();
        push_chunk(&mut surplus, b"IHDR", &ihdr(2, 1, 8, 0, 0));
        push_chunk(&mut surplus, b"IDAT", &zlib_compress(&[0, 7, 9, 0, 1, 2]));
        push_chunk(&mut surplus, b"IEND", &[]);
        let parsed = parse_png(&surplus, true).unwrap();
        assert_eq!(png_decode_pixels(&parsed).unwrap(), vec![7, 9]);

        let evil = include_bytes!("../tests/data/evil_chunklen.png");
        assert!(decode_png_for_pdf(evil).is_err());
        let _ = inspect_graphic_bytes(evil);

        let good = make_png(8, 8, 8, 2, false, &test_pixels(8, 8, 8, 2), &[]);
        assert!(decode_png_for_pdf(&good).is_ok());
        // Chunk length near 4 GiB.
        let mut v = good.clone();
        v[8..12].copy_from_slice(&0xffff_fff0u32.to_be_bytes());
        assert!(decode_png_for_pdf(&v).is_err());
        assert!(inspect_graphic_bytes(&v).is_none());
        // CRC error in a critical chunk.
        let mut v = good.clone();
        v[20] ^= 1;
        assert!(decode_png_for_pdf(&v).unwrap_err().contains("CRC"));
        // Truncated anywhere: never a panic, never a partial image.
        for cut in 0..good.len() - 12 {
            assert!(decode_png_for_pdf(&good[..cut]).is_err(), "cut {cut}");
        }
        // Image far too large: refused before allocating.
        let mut huge = PNG_SIGNATURE.to_vec();
        push_chunk(&mut huge, b"IHDR", &ihdr(1 << 20, 1 << 20, 16, 6, 0));
        push_chunk(&mut huge, b"IDAT", &zlib_compress(&[0; 64]));
        assert!(decode_png_for_pdf(&huge).unwrap_err().contains("too large"));
        // Invalid filter byte, wrong Adler-32, unknown critical chunk, bad bit depth.
        let raw = [7u8, 1, 2, 3];
        let mut v = PNG_SIGNATURE.to_vec();
        push_chunk(&mut v, b"IHDR", &ihdr(1, 1, 8, 2, 0));
        push_chunk(&mut v, b"IDAT", &zlib_compress(&raw));
        assert!(decode_png_for_pdf(&v)
            .unwrap_err()
            .contains("filter type 7"));
        let mut z = zlib_compress(&[0u8, 1, 2, 3]);
        let n = z.len();
        z[n - 1] ^= 0x55;
        let mut v = PNG_SIGNATURE.to_vec();
        push_chunk(&mut v, b"IHDR", &ihdr(1, 1, 8, 2, 0));
        push_chunk(&mut v, b"IDAT", &z);
        assert!(decode_png_for_pdf(&v).unwrap_err().contains("Adler-32"));
        let mut v = PNG_SIGNATURE.to_vec();
        push_chunk(&mut v, b"IHDR", &ihdr(1, 1, 8, 2, 0));
        push_chunk(&mut v, b"XXXX", &[]);
        assert!(decode_png_for_pdf(&v).unwrap_err().contains("critical"));
        let mut v = PNG_SIGNATURE.to_vec();
        push_chunk(&mut v, b"IHDR", &ihdr(1, 1, 4, 2, 0));
        assert!(decode_png_for_pdf(&v).unwrap_err().contains("bit depth"));
    }

    /// Recompute every chunk CRC so mutations reach the decoder.
    fn recrc(png: &mut [u8]) {
        let mut pos = 8;
        while pos + 12 <= png.len() {
            let len =
                u32::from_be_bytes([png[pos], png[pos + 1], png[pos + 2], png[pos + 3]]) as usize;
            let Some(end) = pos.checked_add(8 + len).filter(|&e| e + 4 <= png.len()) else {
                break;
            };
            let c = crc32(&png[pos + 4..end]);
            png[end..end + 4].copy_from_slice(&c.to_be_bytes());
            pos = end + 4;
        }
    }

    /// Deterministic mutations (with and without CRC repair) of several PNG kinds: every
    /// mutant decodes or fails cleanly.
    #[test]
    fn mutated_pngs_never_panic() {
        let cases = [
            make_png(13, 7, 8, 6, false, &test_pixels(13, 7, 8, 6), &[]),
            make_png(13, 7, 16, 4, true, &test_pixels(13, 7, 16, 4), &[]),
            make_png(
                9,
                6,
                4,
                3,
                true,
                &test_pixels(9, 6, 4, 3),
                &[(b"PLTE", vec![9; 48]), (b"tRNS", vec![0; 5])],
            ),
            make_png(
                10,
                3,
                1,
                0,
                false,
                &test_pixels(10, 3, 1, 0),
                &[(b"pHYs", vec![0, 0, 11, 19, 0, 0, 11, 19, 1])],
            ),
        ];
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        let mut rnd = |n: usize| {
            s ^= s << 13;
            s ^= s >> 7;
            s ^= s << 17;
            (s % n.max(1) as u64) as usize
        };
        for png in &cases {
            assert!(decode_png_for_pdf(png).is_ok());
            for iter in 0..300 {
                let mut v = png.clone();
                match iter % 4 {
                    0 => v.truncate(rnd(v.len())),
                    1 | 2 => {
                        for _ in 0..1 + rnd(3) {
                            let p = 8 + rnd(v.len() - 8);
                            v[p] ^= 1 << rnd(8);
                        }
                    }
                    _ => {
                        let p = 8 + rnd(v.len() - 12);
                        v[p..p + 4].fill([0, 0xff, 0x7f, 0x80][rnd(4)]);
                    }
                }
                let _ = decode_png_for_pdf(&v);
                let _ = inspect_graphic_bytes(&v);
                recrc(&mut v);
                let _ = decode_png_for_pdf(&v);
                let _ = inspect_graphic_bytes(&v);
            }
        }
    }

    fn jpeg_with(app14: bool, comps: u8) -> Vec<u8> {
        let mut j = vec![0xff, 0xd8];
        if app14 {
            j.extend_from_slice(&[
                0xff, 0xee, 0x00, 0x0e, b'A', b'd', b'o', b'b', b'e', 0, 100, 0, 0, 0, 0, 2,
            ]);
        }
        let len = 8 + 3 * comps as u16;
        j.extend_from_slice(&[0xff, 0xc0]);
        j.extend_from_slice(&len.to_be_bytes());
        j.extend_from_slice(&[8, 0, 10, 0, 20, comps]);
        for c in 0..comps {
            j.extend_from_slice(&[c + 1, 0x11, 0]);
        }
        j.extend_from_slice(&[0xff, 0xda, 0x00, 0x02, 0xff, 0xd9]);
        j
    }

    #[test]
    fn jpeg_adobe_cmyk_is_detected() {
        let m = inspect_graphic_bytes(&jpeg_with(true, 4)).unwrap();
        assert!(m.jpeg_adobe_inverted_cmyk);
        assert_eq!(
            (m.pixel_width, m.pixel_height, m.color_components),
            (20, 10, 4)
        );
        assert!(
            !inspect_graphic_bytes(&jpeg_with(false, 4))
                .unwrap()
                .jpeg_adobe_inverted_cmyk
        );
        assert!(
            !inspect_graphic_bytes(&jpeg_with(true, 3))
                .unwrap()
                .jpeg_adobe_inverted_cmyk
        );
        assert!(inspect_graphic_bytes(&jpeg_with(false, 2)).is_none());
        let good = jpeg_with(true, 4);
        for cut in 0..good.len() {
            let _ = inspect_graphic_bytes(&good[..cut]);
        }
        for byte in 2..good.len() {
            for pat in [0x00u8, 0xff, 0x80] {
                let mut v = good.clone();
                v[byte] = pat;
                let _ = inspect_graphic_bytes(&v);
            }
        }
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

    #[test]
    fn pdf_objstm_page_tree_and_page_mediabox_override_parse_accurately() {
        // 1) PDF 1.5 with an earlier `/Subtype /Form /BBox [0 0 519 404]` object and the actual
        //    `/Type /Page` (`[0 0 612 792]`) compressed inside `/Type /ObjStm` (`1804.09210` `ch2dcn`).
        let obj20 = b"<< /Type /Page /Contents 21 0 R /MediaBox [0 0 612 792] /Parent 24 0 R >>\n";
        let obj24 = b"<< /Type /Pages /Count 1 /Kids [20 0 R] >>\n";
        let obj431 = b"<< /Type /Catalog /Pages 24 0 R >>\n";
        let off20 = 0usize;
        let off24 = obj20.len();
        let off431 = off24 + obj24.len();
        let header = format!("20 {off20} 24 {off24} 431 {off431}\n");
        let first = header.len();
        let mut objstm_plain = header.into_bytes();
        objstm_plain.extend_from_slice(obj20);
        objstm_plain.extend_from_slice(obj24);
        objstm_plain.extend_from_slice(obj431);
        let objstm_z = zlib_compress(&objstm_plain);

        let page_stream = b"q 1 0 0 1 150 450 cm /Fm1 Do Q\n";
        let page_stream_z = zlib_compress(page_stream);

        let mut pdf15 = Vec::new();
        pdf15.extend_from_slice(b"%PDF-1.5\n");
        pdf15.extend_from_slice(
            b"2 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 519.306 403.653] /Length 10 >>\nstream\n0 0 m 1 1 l\nendstream\nendobj\n",
        );
        pdf15.extend_from_slice(
            format!(
                "21 0 obj\n<< /Filter /FlateDecode /Length {} >>\nstream\n",
                page_stream_z.len()
            )
            .as_bytes(),
        );
        pdf15.extend_from_slice(&page_stream_z);
        pdf15.extend_from_slice(b"\nendstream\nendobj\n");
        pdf15.extend_from_slice(
            format!(
                "23 0 obj\n<< /Type /ObjStm /N 3 /First {first} /Filter /FlateDecode /Length {} >>\nstream\n",
                objstm_z.len()
            )
            .as_bytes(),
        );
        pdf15.extend_from_slice(&objstm_z);
        pdf15.extend_from_slice(b"\nendstream\nendobj\n%%EOF\n");

        let meta15 = inspect_graphic_bytes(&pdf15).expect("inspect PDF 1.5 ObjStm");
        assert_eq!((meta15.pixel_width, meta15.pixel_height), (612, 792));
        let form15 = extract_pdf_page_form(&pdf15).expect("extract PDF 1.5 ObjStm form");
        assert_eq!(form15.bbox_bp, [0.0, 0.0, 612.0, 792.0]);
        assert_eq!(form15.page_obj_id, Some(20));
        assert_eq!(form15.content_stream, page_stream);

        // 2) Two-page PDF where `/Type /Pages` has `/MediaBox [0 0 612 792]` BEFORE `/Type /Page`
        //    overrides (`[0 0 1116 756]` on page 1, `[0 0 400 300]` on page 2).
        let multi = b"%PDF-1.4\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /MediaBox [0 0 612 792] /Count 2 /Kids [3 0 R 4 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 1116 756] /Contents 5 0 R >>\nendobj\n\
4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 300] /Contents 6 0 R >>\nendobj\n\
5 0 obj\n<< /Length 18 >>\nstream\n0 0 1116 756 re S\nendstream\nendobj\n\
6 0 obj\n<< /Length 17 >>\nstream\n0 0 400 300 re f\nendstream\nendobj\n%%EOF\n";
        let m1 = inspect_graphic_page_bytes(multi, 1).expect("page 1 meta");
        assert_eq!((m1.pixel_width, m1.pixel_height, m1.page_count), (1116, 756, 2));
        let m2 = inspect_graphic_page_bytes(multi, 2).expect("page 2 meta");
        assert_eq!((m2.pixel_width, m2.pixel_height, m2.page_count), (400, 300, 2));
        let f2 = extract_pdf_page_form_num(multi, 2).expect("page 2 form");
        assert_eq!(f2.bbox_bp, [0.0, 0.0, 400.0, 300.0]);
        assert!(String::from_utf8_lossy(&f2.content_stream).contains("400 300 re f"));
    }
}
