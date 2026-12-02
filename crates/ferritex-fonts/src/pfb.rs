use ferritex_core::bytes::ByteReader;

/// Binary Adobe Type1 `.pfb` (Printer Font Binary) segment stripper for PDF 1.7 `/FontFile` embedding.
#[derive(Clone, Debug)]
pub struct ParsedPfb {
    pub raw_stream: Vec<u8>,
    pub length1: usize,
    pub length2: usize,
    pub length3: usize,
}

impl ParsedPfb {
    /// Parses `0x80` PFB chunks into a contiguous PDF `/FontFile` stream and exact
    /// `/Length1`, `/Length2`, `/Length3` segment byte counts (PDF 1.7 §9.6.2).
    pub fn parse(pfb_bytes: &[u8]) -> Result<Self, &'static str> {
        let mut r = ByteReader::new(pfb_bytes);
        let mut raw_stream = Vec::with_capacity(pfb_bytes.len());
        let mut length1 = 0usize;
        let mut length2 = 0usize;
        let mut length3 = 0usize;
        let mut seen_binary = false;

        while !r.is_at_end() {
            if r.u8() != Ok(0x80) {
                return Err("expected 0x80 PFB segment marker");
            }
            let seg_type = r.u8().map_err(|_| "truncated PFB segment header")?;
            if seg_type == 3 {
                // End-of-file marker
                break;
            }
            let seg_len = r.u32_le().map_err(|_| "truncated PFB segment length")?;
            let chunk = r
                .bytes_u64(seg_len as u64)
                .map_err(|_| "PFB segment exceeds file size")?;
            let seg_len = chunk.len();
            raw_stream.extend_from_slice(chunk);

            match seg_type {
                1 => {
                    if !seen_binary {
                        length1 += seg_len;
                    } else {
                        length3 += seg_len;
                    }
                }
                2 => {
                    seen_binary = true;
                    length2 += seg_len;
                }
                _ => return Err("unknown PFB segment type"),
            }
        }

        if length1 == 0 || length2 == 0 {
            return Err("incomplete PFB segments");
        }
        Ok(Self {
            raw_stream,
            length1,
            length2,
            length3,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment(kind: u8, data: &[u8]) -> Vec<u8> {
        let mut v = vec![0x80, kind];
        v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        v.extend_from_slice(data);
        v
    }

    fn sample() -> Vec<u8> {
        let mut v = segment(1, b"%!PS-AdobeFont");
        v.extend(segment(2, &[1, 2, 3, 4, 5]));
        v.extend(segment(1, b"cleartomark"));
        v.extend_from_slice(&[0x80, 3]);
        v
    }

    #[test]
    fn parses_segments_and_refuses_huge_lengths() {
        let p = ParsedPfb::parse(&sample()).expect("valid pfb");
        assert_eq!((p.length1, p.length2, p.length3), (14, 5, 11));

        // `pos + seg_len` used to wrap on wasm32 for a length near 4 GiB.
        let mut v = segment(1, b"x");
        v.extend_from_slice(&[0x80, 2, 0xf0, 0xff, 0xff, 0xff, 0]);
        assert_eq!(
            ParsedPfb::parse(&v).unwrap_err(),
            "PFB segment exceeds file size"
        );

        let good = sample();
        for cut in 0..good.len() {
            let _ = ParsedPfb::parse(&good[..cut]);
        }
        for byte in 0..good.len() {
            for bit in 0..8 {
                let mut v = good.clone();
                v[byte] ^= 1 << bit;
                let _ = ParsedPfb::parse(&v);
            }
        }
    }
}
