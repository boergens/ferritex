use std::collections::HashMap;

/// Color palette supporting `xcolor` named colors, `\definecolor`, `\colorlet`,
/// and `blue!70!black` percentage color-mixing expressions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorPalette {
    custom: HashMap<String, u32>,
}

impl Default for ColorPalette {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorPalette {
    pub fn new() -> Self {
        Self {
            custom: HashMap::new(),
        }
    }

    pub fn define_color(&mut self, name: &str, model: &str, spec: &str) {
        if let Some(rgba) = parse_color_model(model, spec) {
            self.custom.insert(name.trim().to_string(), rgba);
        }
    }

    pub fn colorlet(&mut self, name: &str, expr: &str) {
        let rgba = self.resolve(expr);
        self.custom.insert(name.trim().to_string(), rgba);
    }

    /// Resolve an `xcolor` expression such as `"blue"`, `"blue!70!black"`, `"teal!15"`,
    /// `"-red"`, or `"#1d4ed8"` into packed `0xRRGGBBAA`.
    pub fn resolve(&self, raw: &str) -> u32 {
        let mut s = raw.trim();
        if s.is_empty() {
            return 0x0000_00ff;
        }
        let invert = if let Some(rest) = s.strip_prefix('-') {
            s = rest.trim();
            true
        } else {
            false
        };

        if let Some(hex) = s.strip_prefix('#') {
            if let Some(c) = parse_hex_rgba(hex) {
                return if invert { invert_rgba(c) } else { c };
            }
        }

        // Parse `c0!p1!c1!p2!c2...` mixing chain (`c0!p1` implicitly mixes with `white`!)
        let parts: Vec<&str> = s.split('!').map(|p| p.trim()).collect();
        let mut cur = self.lookup_single(parts[0]);
        let mut idx = 1usize;
        while idx < parts.len() {
            let pct = parts[idx]
                .parse::<f64>()
                .map(|v| (v / 100.0).clamp(0.0, 1.0))
                .unwrap_or(1.0);
            let mix_target = if idx + 1 < parts.len() && !parts[idx + 1].is_empty() {
                let t = self.lookup_single(parts[idx + 1]);
                idx += 2;
                t
            } else {
                idx += 1;
                0xffff_ffff // white
            };
            cur = mix_rgba(cur, mix_target, pct);
        }

        if invert {
            invert_rgba(cur)
        } else {
            cur
        }
    }

    fn lookup_single(&self, name: &str) -> u32 {
        if let Some(&c) = self.custom.get(name) {
            return c;
        }
        let lower = name.to_ascii_lowercase();
        if let Some(&c) = self.custom.get(&lower) {
            return c;
        }
        match lower.as_str() {
            "black" => 0x0000_00ff,
            "white" => 0xffff_ffff,
            "red" => 0xdc26_26ff,
            "green" => 0x16a3_4aff,
            "blue" => 0x1d4e_d8ff,
            "cyan" => 0x0891_b2ff,
            "magenta" => 0xc026_d3ff,
            "yellow" => 0xeab3_08ff,
            "gray" | "grey" => 0x6b72_80ff,
            "darkgray" | "darkgrey" => 0x3741_51ff,
            "lightgray" | "lightgrey" => 0xd1d5_dbff,
            "brown" => 0x9240_0eff,
            "lime" => 0x65a3_0dff,
            "olive" => 0x4d7c_0fff,
            "orange" => 0xea58_0cff,
            "pink" => 0xec48_99ff,
            "purple" | "violet" => 0x7c3a_edff,
            "teal" => 0x0d94_88ff,
            "navyblue" | "midnightblue" => 0x1e3a_8aff,
            "royalblue" => 0x2563_ebff,
            "forestgreen" | "darkgreen" => 0x1580_3dff,
            "brickred" | "crimson" | "darkred" | "maroon" => 0x991b_1bff,
            "goldenrod" | "amber" => 0xd977_06ff,
            "turquoise" | "sky" => 0x0284_c7ff,
            "plum" | "indigo" => 0x4f46_e5ff,
            _ => 0x0000_00ff,
        }
    }
}

pub fn parse_color_model(model: &str, spec: &str) -> Option<u32> {
    let m = model.trim();
    let s = spec.trim();
    match m {
        "HTML" | "html" => parse_hex_rgba(s.trim_start_matches('#')),
        "RGB" => {
            let nums: Vec<f64> = s
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .filter_map(|t| t.parse::<f64>().ok())
                .collect();
            if nums.len() >= 3 {
                let r = nums[0].round().clamp(0.0, 255.0) as u32;
                let g = nums[1].round().clamp(0.0, 255.0) as u32;
                let b = nums[2].round().clamp(0.0, 255.0) as u32;
                Some((r << 24) | (g << 16) | (b << 8) | 0xff)
            } else {
                None
            }
        }
        "rgb" => {
            let nums: Vec<f64> = s
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .filter_map(|t| t.parse::<f64>().ok())
                .collect();
            if nums.len() >= 3 {
                let r = (nums[0].clamp(0.0, 1.0) * 255.0).round() as u32;
                let g = (nums[1].clamp(0.0, 1.0) * 255.0).round() as u32;
                let b = (nums[2].clamp(0.0, 1.0) * 255.0).round() as u32;
                Some((r << 24) | (g << 16) | (b << 8) | 0xff)
            } else {
                None
            }
        }
        "gray" | "Gray" => {
            let v = s.parse::<f64>().ok()?;
            let scale = if m == "Gray" { v / 15.0 } else { v };
            let c = (scale.clamp(0.0, 1.0) * 255.0).round() as u32;
            Some((c << 24) | (c << 16) | (c << 8) | 0xff)
        }
        "cmyk" => {
            let nums: Vec<f64> = s
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|t| !t.is_empty())
                .filter_map(|t| t.parse::<f64>().ok())
                .collect();
            if nums.len() >= 4 {
                let c = nums[0].clamp(0.0, 1.0);
                let m_v = nums[1].clamp(0.0, 1.0);
                let y = nums[2].clamp(0.0, 1.0);
                let k = nums[3].clamp(0.0, 1.0);
                let r = ((1.0 - c) * (1.0 - k) * 255.0).round() as u32;
                let g = ((1.0 - m_v) * (1.0 - k) * 255.0).round() as u32;
                let b = ((1.0 - y) * (1.0 - k) * 255.0).round() as u32;
                Some((r << 24) | (g << 16) | (b << 8) | 0xff)
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Parse a PDF operator color string (`"0.2 0.4 0.8 rg"`, `"0.5 g"`, `"0 0 0 1 k"`) for `\pdfcolorstack`.
pub fn parse_pdf_color_cmd(cmd: &str) -> Option<u32> {
    let toks: Vec<&str> = cmd.split_whitespace().collect();
    if toks.len() >= 2 && matches!(*toks.last()?, "g" | "G") {
        let v = toks[0].parse::<f64>().ok()?.clamp(0.0, 1.0);
        let c = (v * 255.0).round() as u32;
        return Some((c << 24) | (c << 16) | (c << 8) | 0xff);
    }
    if toks.len() >= 4 && matches!(*toks.last()?, "rg" | "RG") {
        let r = (toks[0].parse::<f64>().ok()?.clamp(0.0, 1.0) * 255.0).round() as u32;
        let g = (toks[1].parse::<f64>().ok()?.clamp(0.0, 1.0) * 255.0).round() as u32;
        let b = (toks[2].parse::<f64>().ok()?.clamp(0.0, 1.0) * 255.0).round() as u32;
        return Some((r << 24) | (g << 16) | (b << 8) | 0xff);
    }
    if toks.len() >= 5 && matches!(*toks.last()?, "k" | "K") {
        let joined = toks[..4].join(",");
        return parse_color_model("cmyk", &joined);
    }
    None
}

fn parse_hex_rgba(hex: &str) -> Option<u32> {
    let clean = hex.trim();
    if clean.len() == 6 {
        let rgb = u32::from_str_radix(clean, 16).ok()?;
        Some((rgb << 8) | 0xff)
    } else if clean.len() == 3 {
        let mut r = 0u32;
        for ch in clean.chars() {
            let d = ch.to_digit(16)?;
            r = (r << 8) | (d << 4) | d;
        }
        Some((r << 8) | 0xff)
    } else {
        None
    }
}

fn mix_rgba(a: u32, b: u32, pct_a: f64) -> u32 {
    let p = pct_a.clamp(0.0, 1.0);
    let q = 1.0 - p;
    let ar = ((a >> 24) & 0xff) as f64;
    let ag = ((a >> 16) & 0xff) as f64;
    let ab = ((a >> 8) & 0xff) as f64;
    let br = ((b >> 24) & 0xff) as f64;
    let bg = ((b >> 16) & 0xff) as f64;
    let bb = ((b >> 8) & 0xff) as f64;
    let r = (ar * p + br * q).round().clamp(0.0, 255.0) as u32;
    let g = (ag * p + bg * q).round().clamp(0.0, 255.0) as u32;
    let bl = (ab * p + bb * q).round().clamp(0.0, 255.0) as u32;
    (r << 24) | (g << 16) | (bl << 8) | 0xff
}

fn invert_rgba(c: u32) -> u32 {
    let r = 255 - ((c >> 24) & 0xff);
    let g = 255 - ((c >> 16) & 0xff);
    let b = 255 - ((c >> 8) & 0xff);
    (r << 24) | (g << 16) | (b << 8) | (c & 0xff)
}
