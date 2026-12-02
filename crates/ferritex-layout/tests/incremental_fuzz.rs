//! Random edits to a multi-page document: after each one the incremental result must equal a
//! cold compile of the same source, page by page (layout and source spans). This guards early
//! cutoff, checkpoint reuse and span shifting. Deterministic (fixed seed), in-memory files.

use ferritex_layout::{IncrementalEngine, LayoutElement};
use ferritex_vfs::MemoryVfs;

/// A small xorshift generator, so the test needs no crates and repeats exactly.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const WORDS: &[&str] = &[
    "lattice", "theorem", "spectral", "operator", "bounded", "compact", "graph", "random", "walk",
    "measure", "converges", "uniformly", "office", "affine", "difficult", "efficient",
];

fn document(rng: &mut Rng) -> String {
    let mut s = String::from("\\documentclass{article}\n\\begin{document}\n");
    for sec in 1..=10 {
        s.push_str(&format!("\\section{{Section {sec}}}\n"));
        if sec == 7 {
            s.push_str("\\newpage\n");
        }
        for p in 0..4 {
            let n = 30 + rng.below(40);
            let words: Vec<&str> = (0..n).map(|_| WORDS[rng.below(WORDS.len())]).collect();
            s.push_str(&words.join(" "));
            if p == 1 && sec % 3 == 0 {
                s.push_str("\\footnote{A short footnote with some words.}");
            }
            s.push_str(".\n\n");
            if p == 2 {
                s.push_str("\\vspace{2mm}\n");
            }
        }
        if sec == 4 {
            s.push_str("\\begin{figure}[t]\\centering\\rule{100pt}{40pt}\\caption{A box.}\\end{figure}\n");
        }
    }
    s.push_str("\\end{document}\n");
    s
}

/// A random edit at a random place in the body: insert or delete words, change a skip, add a
/// paragraph, or replace a paragraph break by a space.
fn edit(src: &str, rng: &mut Rng) -> String {
    let body_start = src.find("\\begin{document}").unwrap() + 16;
    let body_end = src.rfind("\\end{document}").unwrap();
    let spaces: Vec<usize> = src[body_start..body_end]
        .match_indices(' ')
        .map(|(i, _)| body_start + i)
        .collect();
    let at = spaces[rng.below(spaces.len())];
    match rng.below(5) {
        0 => {
            let w = WORDS[rng.below(WORDS.len())];
            format!("{} {w}{}", &src[..at], &src[at..])
        }
        1 => {
            // delete the word after `at`
            let rest = &src[at + 1..];
            let len = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(0);
            format!("{}{}", &src[..at + 1], &rest[len..])
        }
        2 => {
            let mm = rng.below(30) as i32 - 8;
            match src.match_indices("\\vspace{").nth(rng.below(src.matches("\\vspace{").count().max(1))) {
                Some((i, _)) => {
                    let close = i + src[i..].find('}').unwrap();
                    format!("{}\\vspace{{{mm}mm}}{}", &src[..i], &src[close + 1..])
                }
                None => src.to_string(),
            }
        }
        3 => {
            let n = 5 + rng.below(30);
            let words: Vec<&str> = (0..n).map(|_| WORDS[rng.below(WORDS.len())]).collect();
            format!("{}.\n\n{}{}", &src[..at], words.join(" "), &src[at..])
        }
        _ => match src[at..body_end].find("\n\n") {
            Some(i) => format!("{} {}", &src[..at + i], &src[at + i + 2..]),
            None => src.to_string(),
        },
    }
}

fn spans(page: &ferritex_layout::ShippedPage) -> Vec<(u32, u32, u32)> {
    page.elements
        .iter()
        .filter_map(|e| match e {
            LayoutElement::GlyphRun { span, .. } | LayoutElement::Rule { span, .. } => {
                Some((span.start, span.end, span.line))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn random_edits_compile_incrementally_exactly_like_cold() {
    let vfs = MemoryVfs::new();
    // FERRITEX_FUZZ_SEED / FERRITEX_FUZZ_STEPS run longer or other sequences locally.
    let env = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<u64>().ok());
    let mut rng = Rng(env("FERRITEX_FUZZ_SEED").unwrap_or(0x9e37_79b9_7f4a_7c15) | 1);
    let steps = env("FERRITEX_FUZZ_STEPS").unwrap_or(60) as usize;
    let mut src = document(&mut rng);
    let mut engine = IncrementalEngine::new(&vfs);
    engine.compile_cold(src.as_bytes(), &vfs);
    assert!(engine.pages().len() >= 5, "pages: {}", engine.pages().len());
    let mut cutoffs = 0;
    for step in 0..steps {
        src = edit(&src, &mut rng);
        let upd = engine.compile_incremental(src.as_bytes(), &vfs);
        if upd.stats.cutoff_triggered {
            cutoffs += 1;
        }
        let mut cold = IncrementalEngine::new(&vfs);
        cold.compile_cold(src.as_bytes(), &vfs);
        assert_eq!(engine.pages().len(), cold.pages().len(), "step {step}: page count");
        for (i, (a, b)) in engine.pages().iter().zip(cold.pages()).enumerate() {
            assert_eq!(a.content_hash, b.content_hash, "step {step}: page {} layout differs", i + 1);
            assert_eq!(spans(a), spans(b), "step {step}: page {} source spans differ", i + 1);
        }
    }
    // The edits must exercise early cutoff, or the test checks much less than it claims.
    assert!(cutoffs > 0, "early cutoff never fired");
}
