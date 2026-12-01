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
        let mut pos = 0usize;
        let mut raw_stream = Vec::with_capacity(pfb_bytes.len());
        let mut length1 = 0usize;
        let mut length2 = 0usize;
        let mut length3 = 0usize;
        let mut seen_binary = false;

        while pos < pfb_bytes.len() {
            if pfb_bytes[pos] != 0x80 {
                return Err("expected 0x80 PFB segment marker");
            }
            if pos + 2 > pfb_bytes.len() {
                return Err("truncated PFB segment header");
            }
            let seg_type = pfb_bytes[pos + 1];
            if seg_type == 3 {
                // End-of-file marker
                break;
            }
            if pos + 6 > pfb_bytes.len() {
                return Err("truncated PFB segment length");
            }
            let seg_len = u32::from_le_bytes([
                pfb_bytes[pos + 2],
                pfb_bytes[pos + 3],
                pfb_bytes[pos + 4],
                pfb_bytes[pos + 5],
            ]) as usize;
            pos += 6;
            if pos + seg_len > pfb_bytes.len() {
                return Err("PFB segment exceeds file size");
            }
            let chunk = &pfb_bytes[pos..pos + seg_len];
            pos += seg_len;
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
