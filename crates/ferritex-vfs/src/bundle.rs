use std::sync::Arc;

pub const BUNDLE_MAGIC: &[u8; 8] = b"FTXBND01";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BundleEntry {
    File {
        path: String,
        data: Arc<[u8]>,
    },
    Tfm {
        font_name: String,
        data: Arc<[u8]>,
    },
    Vf {
        font_name: String,
        data: Arc<[u8]>,
    },
    Pfb {
        tfm_name: String,
        ps_name: String,
        data: Arc<[u8]>,
    },
}

/// Tectonic-style compact binary asset bundle (`FTXBND01`) packing TeX Live
/// `.tfm` metrics, `.vf` virtual fonts, `.pfb` Type1 outlines, `hyphen.tex`,
/// and `.rtexfmt` snapshots for `<2ms` pure-WASM / OPFS browser hydration.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetBundle {
    entries: Vec<BundleEntry>,
}

impl AssetBundle {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[BundleEntry] {
        &self.entries
    }

    pub fn add_file(&mut self, path: impl Into<String>, data: impl Into<Arc<[u8]>>) {
        self.entries.push(BundleEntry::File {
            path: path.into(),
            data: data.into(),
        });
    }

    pub fn add_tfm(&mut self, font_name: impl Into<String>, data: impl Into<Arc<[u8]>>) {
        let clean = font_name.into().trim_end_matches(".tfm").to_string();
        self.entries.push(BundleEntry::Tfm {
            font_name: clean,
            data: data.into(),
        });
    }

    pub fn add_vf(&mut self, font_name: impl Into<String>, data: impl Into<Arc<[u8]>>) {
        let clean = font_name.into().trim_end_matches(".vf").to_string();
        self.entries.push(BundleEntry::Vf {
            font_name: clean,
            data: data.into(),
        });
    }

    pub fn add_pfb(
        &mut self,
        tfm_name: impl Into<String>,
        ps_name: impl Into<String>,
        data: impl Into<Arc<[u8]>>,
    ) {
        let clean = tfm_name.into().trim_end_matches(".tfm").to_string();
        self.entries.push(BundleEntry::Pfb {
            tfm_name: clean,
            ps_name: ps_name.into(),
            data: data.into(),
        });
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let payload_est: usize = self
            .entries
            .iter()
            .map(|e| match e {
                BundleEntry::File { path, data } => 7 + path.len() + data.len(),
                BundleEntry::Tfm { font_name, data } | BundleEntry::Vf { font_name, data } => {
                    7 + font_name.len() + data.len()
                }
                BundleEntry::Pfb {
                    tfm_name,
                    ps_name,
                    data,
                } => 9 + tfm_name.len() + ps_name.len() + data.len(),
            })
            .sum();

        let mut out = Vec::with_capacity(12 + payload_est);
        out.extend_from_slice(BUNDLE_MAGIC);
        out.extend_from_slice(&(self.entries.len() as u32).to_le_bytes());

        for entry in &self.entries {
            match entry {
                BundleEntry::File { path, data } => {
                    out.push(0u8);
                    write_str16(&mut out, path);
                    write_bytes32(&mut out, data);
                }
                BundleEntry::Tfm { font_name, data } => {
                    out.push(1u8);
                    write_str16(&mut out, font_name);
                    write_bytes32(&mut out, data);
                }
                BundleEntry::Vf { font_name, data } => {
                    out.push(2u8);
                    write_str16(&mut out, font_name);
                    write_bytes32(&mut out, data);
                }
                BundleEntry::Pfb {
                    tfm_name,
                    ps_name,
                    data,
                } => {
                    out.push(3u8);
                    write_str16(&mut out, tfm_name);
                    write_str16(&mut out, ps_name);
                    write_bytes32(&mut out, data);
                }
            }
        }

        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 12 || &bytes[0..8] != BUNDLE_MAGIC {
            return Err(String::from("invalid FTXBND01 bundle header"));
        }
        let count = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        let mut cursor = 12usize;
        let mut entries = Vec::with_capacity(count.min(4096));

        for _ in 0..count {
            if cursor >= bytes.len() {
                return Err(String::from("truncated bundle entry kind"));
            }
            let kind = bytes[cursor];
            cursor += 1;
            match kind {
                0 => {
                    let path = read_str16(bytes, &mut cursor)?;
                    let data = read_bytes32(bytes, &mut cursor)?;
                    entries.push(BundleEntry::File { path, data });
                }
                1 => {
                    let font_name = read_str16(bytes, &mut cursor)?;
                    let data = read_bytes32(bytes, &mut cursor)?;
                    entries.push(BundleEntry::Tfm { font_name, data });
                }
                2 => {
                    let font_name = read_str16(bytes, &mut cursor)?;
                    let data = read_bytes32(bytes, &mut cursor)?;
                    entries.push(BundleEntry::Vf { font_name, data });
                }
                3 => {
                    let tfm_name = read_str16(bytes, &mut cursor)?;
                    let ps_name = read_str16(bytes, &mut cursor)?;
                    let data = read_bytes32(bytes, &mut cursor)?;
                    entries.push(BundleEntry::Pfb {
                        tfm_name,
                        ps_name,
                        data,
                    });
                }
                other => {
                    return Err(format!("unknown bundle entry kind {other}"));
                }
            }
        }

        Ok(Self { entries })
    }
}

fn write_str16(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let len = b.len().min(u16::MAX as usize);
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&b[..len]);
}

fn write_bytes32(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
}

fn read_str16(bytes: &[u8], cursor: &mut usize) -> Result<String, String> {
    if *cursor + 2 > bytes.len() {
        return Err(String::from("truncated string length in bundle"));
    }
    let len = u16::from_le_bytes([bytes[*cursor], bytes[*cursor + 1]]) as usize;
    *cursor += 2;
    if *cursor + len > bytes.len() {
        return Err(String::from("truncated string bytes in bundle"));
    }
    let s = std::str::from_utf8(&bytes[*cursor..*cursor + len])
        .map_err(|_| String::from("invalid utf-8 string in bundle"))?
        .to_string();
    *cursor += len;
    Ok(s)
}

fn read_bytes32(bytes: &[u8], cursor: &mut usize) -> Result<Arc<[u8]>, String> {
    if *cursor + 4 > bytes.len() {
        return Err(String::from("truncated payload length in bundle"));
    }
    let len = u32::from_le_bytes([
        bytes[*cursor],
        bytes[*cursor + 1],
        bytes[*cursor + 2],
        bytes[*cursor + 3],
    ]) as usize;
    *cursor += 4;
    if *cursor + len > bytes.len() {
        return Err(String::from("truncated payload bytes in bundle"));
    }
    let arc: Arc<[u8]> = Arc::from(&bytes[*cursor..*cursor + len]);
    *cursor += len;
    Ok(arc)
}
