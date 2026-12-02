use std::collections::HashMap;

use crate::bytes::ByteReader;

#[derive(Clone, Debug, Default)]
struct TrieNode {
    /// Sorted `(ascii_byte, child_node_index)` transitions.
    edges: Vec<(u8, u32)>,
    /// `(relative_offset, weight)` pairs ending at this trie node.
    outputs: Vec<(u8, u8)>,
}

impl TrieNode {
    #[inline]
    fn find_child(&self, b: u8) -> Option<u32> {
        self.edges
            .binary_search_by_key(&b, |&(ch, _)| ch)
            .ok()
            .map(|idx| self.edges[idx].1)
    }

    fn get_or_insert_child(&mut self, b: u8, next_id: u32) -> (u32, bool) {
        match self.edges.binary_search_by_key(&b, |&(ch, _)| ch) {
            Ok(idx) => (self.edges[idx].1, false),
            Err(pos) => {
                self.edges.insert(pos, (b, next_id));
                (next_id, true)
            }
        }
    }
}

/// Knuth–Liang word hyphenation dictionary (`\patterns` trie + `\hyphenation` exceptions).
/// Immutable once built (or wrapped in `Arc`), serializable into `.rtexfmt` format dumps.
#[derive(Clone, Debug)]
pub struct HyphenationDict {
    nodes: Vec<TrieNode>,
    exceptions: HashMap<String, Vec<usize>>,
    pattern_count: usize,
}

impl Default for HyphenationDict {
    fn default() -> Self {
        Self::new()
    }
}

impl HyphenationDict {
    pub fn new() -> Self {
        Self {
            nodes: vec![TrieNode::default()],
            exceptions: HashMap::new(),
            pattern_count: 0,
        }
    }

    #[inline]
    pub fn pattern_count(&self) -> usize {
        self.pattern_count
    }

    #[inline]
    pub fn exception_count(&self) -> usize {
        self.exceptions.len()
    }

    /// Insert a single Liang pattern such as `".ach4"`, `"4z1z2"`, or `"as1p"`.
    pub fn insert_pattern(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut letters: Vec<u8> = Vec::with_capacity(trimmed.len());
        let mut weights: Vec<u8> = vec![0];

        for ch in trimmed.chars() {
            if let Some(d) = ch.to_digit(10) {
                if let Some(last) = weights.last_mut() {
                    *last = (*last).max(d as u8);
                }
            } else {
                let lower = ch.to_ascii_lowercase();
                letters.push(lower as u8);
                weights.push(0);
            }
        }
        if letters.is_empty() {
            return;
        }

        let mut cur = 0u32;
        for &b in &letters {
            let next_candidate = self.nodes.len() as u32;
            let (child, allocated) = self.nodes[cur as usize].get_or_insert_child(b, next_candidate);
            if allocated {
                self.nodes.push(TrieNode::default());
            }
            cur = child;
        }

        let node = &mut self.nodes[cur as usize];
        for (offset, &w) in weights.iter().enumerate() {
            if w > 0 {
                let off_u8 = offset as u8;
                if let Some(existing) = node.outputs.iter_mut().find(|(o, _)| *o == off_u8) {
                    existing.1 = existing.1.max(w);
                } else {
                    node.outputs.push((off_u8, w));
                }
            }
        }
        self.pattern_count += 1;
    }

    /// Insert a hyphenation exception such as `"as-so-ciate"` or `"ta-ble"`.
    pub fn insert_exception(&mut self, raw: &str) {
        let mut clean = String::new();
        let mut breaks = Vec::new();
        for ch in raw.trim().chars() {
            if ch == '-' {
                if !clean.is_empty() {
                    breaks.push(clean.len());
                }
            } else if ch.is_ascii_alphabetic() {
                clean.push(ch.to_ascii_lowercase());
            }
        }
        if !clean.is_empty() {
            self.exceptions.insert(clean, breaks);
        }
    }

    /// Compute valid hyphenation break byte offsets inside an ASCII alphabetic word
    /// respecting `\lefthyphenmin` and `\righthyphenmin`.
    pub fn hyphenate(&self, word: &str, left_min: usize, right_min: usize) -> Vec<usize> {
        let char_len = word.len();
        if char_len < left_min.saturating_add(right_min)
            || !word.bytes().all(|b| b.is_ascii_alphabetic())
        {
            return Vec::new();
        }
        let lower = word.to_ascii_lowercase();
        if let Some(exc) = self.exceptions.get(&lower) {
            return exc
                .iter()
                .copied()
                .filter(|&idx| idx >= left_min && idx.saturating_add(right_min) <= char_len)
                .collect();
        }
        if self.pattern_count == 0 {
            return Vec::new();
        }

        // Surround word with `.` markers: `.w o r d.` -> length `L = char_len + 2`
        let mut probe = Vec::with_capacity(char_len + 2);
        probe.push(b'.');
        probe.extend_from_slice(lower.as_bytes());
        probe.push(b'.');

        // `scores[k]` stores weight BEFORE `probe[k]`, so `scores[1 + i]` is weight before `word[i]`.
        let mut scores = vec![0u8; probe.len() + 1];
        for start in 0..probe.len() {
            let mut node_idx = 0u32;
            for end in start..probe.len() {
                let Some(next_idx) = self.nodes[node_idx as usize].find_child(probe[end]) else {
                    break;
                };
                node_idx = next_idx;
                let matched_len = end - start + 1;
                for &(rel_off, weight) in &self.nodes[node_idx as usize].outputs {
                    let pos = start + (rel_off as usize);
                    if pos <= start + matched_len && pos < scores.len() {
                        scores[pos] = scores[pos].max(weight);
                    }
                }
            }
        }

        let mut breaks = Vec::new();
        let lm = left_min.max(1);
        let rm = right_min.max(1);
        for split_pos in lm..=(char_len.saturating_sub(rm)) {
            // `split_pos` in `word` corresponds to `1 + split_pos` in `probe`
            if (scores[1 + split_pos] & 1) == 1 {
                breaks.push(split_pos);
            }
        }
        breaks
    }

    pub fn encode_binary(&self, out: &mut Vec<u8>) {
        write_u32(out, self.pattern_count as u32);
        write_u32(out, self.nodes.len() as u32);
        for node in &self.nodes {
            write_u16(out, node.edges.len() as u16);
            for &(ch, target) in &node.edges {
                out.push(ch);
                write_u32(out, target);
            }
            write_u16(out, node.outputs.len() as u16);
            for &(off, w) in &node.outputs {
                out.push(off);
                out.push(w);
            }
        }
        write_u32(out, self.exceptions.len() as u32);
        let mut sorted_exc: Vec<_> = self.exceptions.iter().collect();
        sorted_exc.sort_by_key(|(k, _)| *k);
        for (word, brks) in sorted_exc {
            write_str(out, word);
            write_u16(out, brks.len() as u16);
            for &b in brks {
                write_u16(out, b as u16);
            }
        }
    }

    /// Decode a dictionary written by [`HyphenationDict::encode_binary`] starting at
    /// `bytes[*cursor]` and advance `cursor` past it.
    pub fn decode_binary(bytes: &[u8], cursor: &mut usize) -> Result<Self, String> {
        let mut r = ByteReader::at(bytes, *cursor)?;
        let dict = Self::decode_from(&mut r)?;
        *cursor = r.position();
        Ok(dict)
    }

    /// Decode a dictionary from `r`. Every count is checked against the remaining bytes before
    /// it sizes an allocation, and every trie edge must point at an existing node, so a decoded
    /// dictionary can never make [`HyphenationDict::hyphenate`] index out of bounds.
    pub fn decode_from(r: &mut ByteReader<'_>) -> Result<Self, String> {
        let pattern_count = r.u32_le()? as usize;
        let raw_nodes = r.u32_le()?;
        // A node is at least two u16 lengths.
        let node_count = r.count(raw_nodes as u64, 4, MAX_TRIE_ITEMS, "hyphenation trie node")?;
        if node_count == 0 {
            return Err("hyphenation trie has no root node".into());
        }
        let mut nodes = Vec::with_capacity(node_count);
        for _ in 0..node_count {
            let raw_edges = r.u16_le()?;
            let e_len = r.count(raw_edges as u64, 5, 256, "hyphenation trie edge")?;
            let mut edges: Vec<(u8, u32)> = Vec::with_capacity(e_len);
            for _ in 0..e_len {
                let ch = r.u8()?;
                let target = r.u32_le()?;
                if target as usize >= node_count {
                    return Err(format!(
                        "hyphenation trie edge points at node {target} of {node_count}"
                    ));
                }
                if edges.last().is_some_and(|&(prev, _)| ch <= prev) {
                    return Err("hyphenation trie edges are not sorted".into());
                }
                edges.push((ch, target));
            }
            let raw_outputs = r.u16_le()?;
            let o_len = r.count(raw_outputs as u64, 2, 256, "hyphenation trie output")?;
            let mut outputs = Vec::with_capacity(o_len);
            for _ in 0..o_len {
                let off = r.u8()?;
                let w = r.u8()?;
                outputs.push((off, w));
            }
            nodes.push(TrieNode { edges, outputs });
        }
        let raw_exc = r.u32_le()?;
        // An exception is at least a u32 string length plus a u16 break count.
        let exc_count = r.count(raw_exc as u64, 6, MAX_TRIE_ITEMS, "hyphenation exception")?;
        let mut exceptions = HashMap::with_capacity(exc_count);
        for _ in 0..exc_count {
            let w = read_str(r)?;
            let raw_breaks = r.u16_le()?;
            let b_len = r.count(raw_breaks as u64, 2, usize::MAX, "hyphenation break")?;
            let mut brks = Vec::with_capacity(b_len);
            for _ in 0..b_len {
                brks.push(r.u16_le()? as usize);
            }
            exceptions.insert(w, brks);
        }
        Ok(Self {
            nodes,
            exceptions,
            pattern_count,
        })
    }
}

/// Upper bound on trie nodes and on exceptions accepted from a format file.
const MAX_TRIE_ITEMS: usize = 1 << 24;

#[inline]
pub(crate) fn write_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
#[inline]
pub(crate) fn write_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
#[inline]
pub(crate) fn write_i32(out: &mut Vec<u8>, v: i32) {
    out.extend_from_slice(&v.to_le_bytes());
}
#[inline]
pub(crate) fn write_str(out: &mut Vec<u8>, s: &str) {
    write_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

/// Read a `u32`-length-prefixed UTF-8 string as written by [`write_str`].
pub(crate) fn read_str(r: &mut ByteReader<'_>) -> Result<String, String> {
    let len = r.u32_le()?;
    let raw = r.bytes_u64(len as u64)?;
    core::str::from_utf8(raw)
        .map(str::to_string)
        .map_err(|e| format!("invalid utf8 in format file: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn liang_hyphenation_patterns_and_exceptions() {
        let mut dict = HyphenationDict::new();
        // Classic TeXbook Liang example for "hyphenation": hy-phen-ation
        for pat in ["hy3ph", "2p1h", "ph2e", "hen5a", "2n1a", "1tio", "2io", "o2n"] {
            dict.insert_pattern(pat);
        }
        dict.insert_exception("ta-ble");

        assert_eq!(dict.hyphenate("table", 2, 3), vec![2]);
        let hyph = dict.hyphenate("hyphenation", 2, 3);
        assert!(hyph.contains(&2), "expected hy- break in {hyph:?}");
        assert!(hyph.contains(&6), "expected -phen- break in {hyph:?}");
        // Absurd \lefthyphenmin / \righthyphenmin must not overflow.
        assert!(dict.hyphenate("table", usize::MAX, usize::MAX).is_empty());
        assert!(dict.hyphenate("table", 1, usize::MAX).is_empty());
    }

    fn decode(bytes: &[u8]) -> Result<HyphenationDict, String> {
        let mut cur = 0;
        let d = HyphenationDict::decode_binary(bytes, &mut cur)?;
        assert_eq!(cur, bytes.len());
        Ok(d)
    }

    /// One-node trie with the given edges, no outputs, no exceptions.
    fn one_node(edges: &[(u8, u32)]) -> Vec<u8> {
        let mut b = Vec::new();
        write_u32(&mut b, 1);
        write_u32(&mut b, 1);
        write_u16(&mut b, edges.len() as u16);
        for &(ch, t) in edges {
            b.push(ch);
            write_u32(&mut b, t);
        }
        write_u16(&mut b, 0);
        write_u32(&mut b, 0);
        b
    }

    // Reviewer reproducer `plain_flip0117987b1.rtexfmt`: one flipped bit in a trie edge target
    // loaded fine and then panicked with an index out of bounds in `hyphenate`.
    #[test]
    fn corrupt_tries_are_refused() {
        let mut dict = HyphenationDict::new();
        for pat in [
            "hy3ph", "2p1h", "ph2e", "hen5a", "2n1a", "1tio", "2io", "o2n",
        ] {
            dict.insert_pattern(pat);
        }
        dict.insert_exception("ta-ble");
        let mut good = Vec::new();
        dict.encode_binary(&mut good);
        let back = decode(&good).expect("round trip");
        assert_eq!(
            back.hyphenate("hyphenation", 2, 3),
            dict.hyphenate("hyphenation", 2, 3)
        );

        assert!(decode(&one_node(&[(b'a', 0)])).is_ok());
        let e = decode(&one_node(&[(b'a', 7)])).unwrap_err();
        assert!(e.contains("points at node 7 of 1"), "{e}");
        let e = decode(&one_node(&[(b'b', 0), (b'a', 0)])).unwrap_err();
        assert!(e.contains("not sorted"), "{e}");

        let mut empty = Vec::new();
        write_u32(&mut empty, 1);
        write_u32(&mut empty, 0);
        write_u32(&mut empty, 0);
        assert!(decode(&empty).unwrap_err().contains("no root"));

        // Huge node / exception counts must fail before allocating.
        let mut huge = Vec::new();
        write_u32(&mut huge, 1);
        write_u32(&mut huge, u32::MAX);
        assert!(decode(&huge).unwrap_err().contains("implausible"));
        let mut huge_exc = one_node(&[]);
        let n = huge_exc.len();
        huge_exc[n - 4..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&huge_exc).unwrap_err().contains("implausible"));

        // Every single-bit flip of the encoded dictionary decodes or fails cleanly, and any
        // accepted dictionary hyphenates without panicking.
        for byte in 0..good.len() {
            for bit in 0..8 {
                let mut v = good.clone();
                v[byte] ^= 1 << bit;
                let mut cur = 0;
                if let Ok(d) = HyphenationDict::decode_binary(&v, &mut cur) {
                    let _ = d.hyphenate("hyphenation", 2, 3);
                    let _ = d.hyphenate("table", 2, 3);
                }
            }
        }
    }
}
