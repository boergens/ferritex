use std::sync::Arc;

use ferritex_core::bytes::ByteReader;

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

    /// Parse a `FTXBND01` bundle. Every length is checked against the bytes that remain before
    /// anything is allocated, so a corrupt or hostile bundle yields `Err`, never a panic, an
    /// abort, or (on `wasm32`) a trap from a wrapped `cursor + len`.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        Self::parse(bytes).map_err(|e| format!("invalid FTXBND01 bundle: {e}"))
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let mut r = ByteReader::new(bytes);
        if r.bytes(8).ok() != Some(&BUNDLE_MAGIC[..]) {
            return Err(String::from("bad header"));
        }
        let raw = r.u32_le()?;
        // kind + u16 name length + u32 payload length
        let count = r.count(raw as u64, 7, MAX_BUNDLE_ENTRIES, "entry")?;
        let mut entries = Vec::with_capacity(count);

        for _ in 0..count {
            let entry = match r.u8()? {
                0 => {
                    let path = read_str16(&mut r)?;
                    let data = read_bytes32(&mut r)?;
                    BundleEntry::File { path, data }
                }
                1 => {
                    let font_name = read_str16(&mut r)?;
                    let data = read_bytes32(&mut r)?;
                    BundleEntry::Tfm { font_name, data }
                }
                2 => {
                    let font_name = read_str16(&mut r)?;
                    let data = read_bytes32(&mut r)?;
                    BundleEntry::Vf { font_name, data }
                }
                3 => {
                    let tfm_name = read_str16(&mut r)?;
                    let ps_name = read_str16(&mut r)?;
                    let data = read_bytes32(&mut r)?;
                    BundleEntry::Pfb {
                        tfm_name,
                        ps_name,
                        data,
                    }
                }
                other => {
                    return Err(format!("unknown entry kind {other}"));
                }
            };
            entries.push(entry);
        }
        if !r.is_at_end() {
            return Err(format!("{} unexpected trailing bytes", r.remaining()));
        }

        Ok(Self { entries })
    }
}

/// Upper bound on the number of entries accepted from a bundle file.
const MAX_BUNDLE_ENTRIES: usize = 1 << 20;

fn write_str16(out: &mut Vec<u8>, s: &str) {
    let mut len = s.len().min(u16::MAX as usize);
    while !s.is_char_boundary(len) {
        len -= 1;
    }
    out.extend_from_slice(&(len as u16).to_le_bytes());
    out.extend_from_slice(&s.as_bytes()[..len]);
}

fn write_bytes32(out: &mut Vec<u8>, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
}

fn read_str16(r: &mut ByteReader<'_>) -> Result<String, String> {
    let len = r.u16_le()? as usize;
    let raw = r.bytes(len)?;
    std::str::from_utf8(raw)
        .map(str::to_string)
        .map_err(|_| String::from("invalid utf-8 name"))
}

fn read_bytes32(r: &mut ByteReader<'_>) -> Result<Arc<[u8]>, String> {
    let len = r.u32_le()?;
    Ok(Arc::from(r.bytes_u64(len as u64)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> AssetBundle {
        let mut b = AssetBundle::new();
        b.add_file("hyphen.tex", &b"\\patterns{a1b}"[..]);
        b.add_tfm("cmr10.tfm", &b"tfm"[..]);
        b.add_vf("ptmr7t.vf", &b"vf"[..]);
        b.add_pfb("cmr10", "CMR10", &b"\x80\x01pfb"[..]);
        b
    }

    // Reviewer reproducer `evil_len.ftxbundle` (22 bytes): a payload length of ~4 GiB made
    // `cursor + len` wrap on wasm32 and trap.
    #[test]
    fn evil_lengths_are_refused() {
        let evil = include_bytes!("../tests/data/evil_len.ftxbundle");
        assert!(AssetBundle::from_bytes(evil).is_err());

        let mut v = BUNDLE_MAGIC.to_vec();
        v.extend_from_slice(&1u32.to_le_bytes());
        v.push(0);
        v.extend_from_slice(&1u16.to_le_bytes());
        v.push(b'a');
        v.extend_from_slice(&0xffff_fff0u32.to_le_bytes());
        let e = AssetBundle::from_bytes(&v).unwrap_err();
        assert!(e.contains("unexpected end of data"), "{e}");

        let mut v = BUNDLE_MAGIC.to_vec();
        v.extend_from_slice(&u32::MAX.to_le_bytes());
        let e = AssetBundle::from_bytes(&v).unwrap_err();
        assert!(e.contains("implausible entry count"), "{e}");

        let mut v = sample().to_bytes();
        v.push(0);
        assert!(AssetBundle::from_bytes(&v)
            .unwrap_err()
            .contains("trailing"));
        assert!(AssetBundle::from_bytes(b"FTXBND0").is_err());
        assert!(AssetBundle::from_bytes(b"FTXBND02\0\0\0\0").is_err());
    }

    #[test]
    fn long_names_are_cut_at_a_char_boundary() {
        let mut b = AssetBundle::new();
        let name = "\u{e9}".repeat(40_000);
        b.add_file(name, &b"x"[..]);
        let back = AssetBundle::from_bytes(&b.to_bytes()).expect("round trip");
        match &back.entries()[0] {
            BundleEntry::File { path, .. } => assert_eq!(path.len(), 65_534),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Deterministic truncations and bit flips: every mutant parses or fails cleanly.
    #[test]
    fn mutated_bundles_never_panic() {
        let good = sample().to_bytes();
        assert_eq!(AssetBundle::from_bytes(&good).unwrap(), sample());
        for cut in 0..good.len() {
            assert!(AssetBundle::from_bytes(&good[..cut]).is_err(), "cut {cut}");
        }
        for byte in 0..good.len() {
            for bit in 0..8 {
                let mut v = good.clone();
                v[byte] ^= 1 << bit;
                let _ = AssetBundle::from_bytes(&v);
            }
            let mut v = good.clone();
            let end = (byte + 4).min(v.len());
            v[byte..end].fill(0xff);
            let _ = AssetBundle::from_bytes(&v);
        }
    }
}
