//! Running external reference tools (`pdflatex`, `pdftotext`, `pdfinfo`) and a child
//! `ferritex build`, and comparing their outputs. Shared by `ferritex bench` and `ferritex corpus`.
//!
//! Nothing here hides a failure: a missing tool, a failed run or an unreadable output is returned
//! as such, with the first error line, so that callers can print it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

/// Outputs closer to pdflatex's than these count as "close" (the corpus pass criterion and the
/// `bench` fidelity check). They are deliberately strict: identical page counts, and nearly all
/// of pdflatex's words in the same order in Ferritex's text (and vice versa).
pub const MAX_PAGE_COUNT_DIFF: usize = 0;
pub const MIN_TEXT_RECALL: f64 = 0.98;
pub const MIN_TEXT_PRECISION: f64 = 0.98;
/// pdflatex is rerun while its log asks for it ("Rerun to get ..."), up to this many passes.
pub const MAX_PDFLATEX_PASSES: usize = 4;

/// Wall-clock result of one external process.
#[derive(Clone, Debug)]
pub struct ProcessRun {
    pub wall_ms: f64,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Clone, Debug)]
pub enum RunError {
    /// The program is not on `PATH`.
    Missing(String),
    /// It could not be started for another reason.
    Spawn(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Missing(p) => write!(f, "`{p}` not found on PATH"),
            RunError::Spawn(e) => write!(f, "could not start: {e}"),
        }
    }
}

pub fn run_timed(cmd: &mut Command) -> Result<ProcessRun, RunError> {
    let program = cmd.get_program().to_string_lossy().into_owned();
    let t0 = Instant::now();
    let out = cmd.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            RunError::Missing(program.clone())
        } else {
            RunError::Spawn(format!("{program}: {e}"))
        }
    })?;
    let wall_ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok(ProcessRun {
        wall_ms,
        success: out.status.success(),
        exit_code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

/// True if `program` can be started (used to report missing tools up front).
pub fn tool_available(program: &str, probe_arg: &str) -> bool {
    Command::new(program)
        .arg(probe_arg)
        .output()
        .map(|_| true)
        .unwrap_or(false)
}

/// Result of compiling one document with pdflatex, rerunning until cross-references settle.
#[derive(Clone, Debug)]
pub struct PdflatexRun {
    /// Wall time of each pass, in order.
    pub pass_ms: Vec<f64>,
    /// `None` if every pass succeeded; otherwise the first error line of the failing pass.
    pub error: Option<String>,
    /// Page count from the log ("Output written on X (N pages").
    pub log_pages: Option<usize>,
    pub pdf_path: PathBuf,
    /// Whether the PDF existed when pdflatex finished (the work directory may be gone by the
    /// time a report is printed, so this is recorded, not looked up later).
    pub pdf_written: bool,
}

impl PdflatexRun {
    pub fn total_ms(&self) -> f64 {
        self.pass_ms.iter().sum()
    }
    pub fn ok(&self) -> bool {
        self.error.is_none() && self.pdf_written
    }
}

/// Compile `dir/tex_name` with `pdflatex -interaction=nonstopmode -halt-on-error`, rerunning
/// while the log says "Rerun to get ..." (at most `MAX_PDFLATEX_PASSES` passes).
pub fn run_pdflatex(dir: &Path, tex_name: &str) -> Result<PdflatexRun, RunError> {
    let stem = Path::new(tex_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("paper")
        .to_string();
    let log_path = dir.join(format!("{stem}.log"));
    let pdf_path = dir.join(format!("{stem}.pdf"));
    let mut pass_ms = Vec::new();
    let mut error = None;
    let mut log_pages = None;
    for _ in 0..MAX_PDFLATEX_PASSES {
        let run = run_timed(
            Command::new("pdflatex")
                .arg("-interaction=nonstopmode")
                .arg("-halt-on-error")
                .arg("-file-line-error")
                .arg(tex_name)
                .env("max_print_line", "1000")
                .current_dir(dir),
        )?;
        pass_ms.push(run.wall_ms);
        let log = std::fs::read_to_string(&log_path)
            .unwrap_or_else(|_| run.stdout.clone());
        if !run.success {
            error = Some(
                first_tex_error(&log)
                    .or_else(|| first_tex_error(&run.stdout))
                    .unwrap_or_else(|| format!("pdflatex exited with {:?}", run.exit_code)),
            );
            break;
        }
        log_pages = output_written_pages(&log);
        if !log.contains("Rerun to get") {
            break;
        }
    }
    Ok(PdflatexRun {
        pass_ms,
        error,
        log_pages,
        pdf_written: pdf_path.is_file(),
        pdf_path,
    })
}

/// The first error of a TeX log, with its `l.N` source line if the log has one.
pub fn first_tex_error(log: &str) -> Option<String> {
    let lines: Vec<&str> = log.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let is_bang = line.starts_with("! ");
        // `-file-line-error` style: `./paper.tex:12: Undefined control sequence.`
        let is_file_line = !is_bang && file_line_error_prefix(line);
        if !is_bang && !is_file_line {
            continue;
        }
        let mut msg = line.trim().to_string();
        if is_bang {
            if let Some(l) = lines[i + 1..]
                .iter()
                .take(12)
                .find(|l| l.starts_with("l."))
            {
                msg.push_str(&format!(" [{}]", l.trim()));
            }
        }
        return Some(msg);
    }
    None
}

fn file_line_error_prefix(line: &str) -> bool {
    // `<path>:<digits>: <message>`
    let Some(colon) = line.find(".tex:").or_else(|| line.find(".sty:")).or_else(|| line.find(".cls:")) else {
        return false;
    };
    let rest = &line[colon + 5..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    !digits.is_empty() && rest[digits.len()..].starts_with(": ")
}

/// "Output written on paper.pdf (28 pages, 262133 bytes)." -> 28
pub fn output_written_pages(log: &str) -> Option<usize> {
    let idx = log.find("Output written on ")?;
    let after = &log[idx..];
    let open = after.find('(')?;
    let digits: String = after[open + 1..]
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// Run `<ferritex> build <tex_name> -o <pdf_name>` in `dir` as a separate process.
pub fn run_ferritex_build(
    exe: &Path,
    dir: &Path,
    tex_name: &str,
    pdf_name: &str,
) -> Result<ProcessRun, RunError> {
    run_timed(
        Command::new(exe)
            .arg("build")
            .arg(tex_name)
            .arg("-o")
            .arg(pdf_name)
            .current_dir(dir),
    )
}

/// "exit 1", or "killed by a signal" when the process has no exit code.
pub fn exit_text(run: &ProcessRun) -> String {
    match run.exit_code {
        Some(c) => format!("exit {c}"),
        None => "killed by a signal".to_string(),
    }
}

/// First non-empty line of stderr, else of stdout (for reporting a failed child process).
pub fn first_output_line(run: &ProcessRun) -> String {
    run.stderr
        .lines()
        .chain(run.stdout.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("(no output)")
        .to_string()
}

/// `pdfinfo` page count.
pub fn pdfinfo_pages(pdf: &Path) -> Result<usize, String> {
    let run = run_timed(Command::new("pdfinfo").arg(pdf)).map_err(|e| e.to_string())?;
    if !run.success {
        return Err(format!("pdfinfo failed: {}", first_output_line(&run)));
    }
    run.stdout
        .lines()
        .find_map(|l| l.strip_prefix("Pages:"))
        .and_then(|v| v.trim().parse().ok())
        .ok_or_else(|| "pdfinfo printed no page count".to_string())
}

/// `pdftotext -raw -enc UTF-8 <pdf> -`: text in content-stream order, i.e. the order in which
/// the engine typeset it. pdftotext's default reading-order reconstruction re-sorts blocks
/// heuristically (two-column pages, display math), which scrambles both engines' text in
/// different ways and measured mostly pdftotext's heuristics.
pub fn pdftotext(pdf: &Path) -> Result<String, String> {
    let run = run_timed(
        Command::new("pdftotext")
            .arg("-raw")
            .arg("-enc")
            .arg("UTF-8")
            .arg(pdf)
            .arg("-"),
    )
    .map_err(|e| e.to_string())?;
    if !run.success {
        return Err(format!("pdftotext failed: {}", first_output_line(&run)));
    }
    Ok(run.stdout)
}

/// Word-level agreement between a reference text (pdflatex's) and a candidate (Ferritex's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSimilarity {
    pub reference_words: usize,
    pub candidate_words: usize,
    /// Length of the longest common subsequence of the two word sequences.
    pub common_in_order: usize,
}

impl TextSimilarity {
    /// Fraction of the reference's words found, in order, in the candidate.
    pub fn recall(&self) -> f64 {
        if self.reference_words == 0 {
            return if self.candidate_words == 0 { 1.0 } else { 0.0 };
        }
        self.common_in_order as f64 / self.reference_words as f64
    }
    /// Fraction of the candidate's words found, in order, in the reference.
    pub fn precision(&self) -> f64 {
        if self.candidate_words == 0 {
            return if self.reference_words == 0 { 1.0 } else { 0.0 };
        }
        self.common_in_order as f64 / self.candidate_words as f64
    }
}

/// Fold an accented Latin letter (already lowercased) to its base letter, so that a precomposed
/// "é" and "e" + U+0301 (which the two engines' PDFs extract differently) compare equal.
fn fold_accent(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ý' | 'ÿ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        // MICRO SIGN is a compatibility form of GREEK SMALL LETTER MU (NFKC).
        'µ' => 'μ',
        c => c,
    }
}

/// Split extracted PDF text into comparable words:
/// - ligature code points (U+FB00..U+FB06) are expanded, accented Latin letters are folded to
///   their base letter, combining accents (U+0300..U+036F) are dropped, and the micro sign is
///   read as Greek mu, so Unicode normalization forms do not count as differences;
/// - a token ending in a hyphen is joined with the next token (line-end hyphenation);
/// - hyphens inside a word are dropped (`copy-on-write` -> `copyonwrite`), so explicit and
///   discretionary hyphens compare equal whether or not a line break falls there;
/// - any other non-alphanumeric character separates words; everything is lowercased.
pub fn normalize_words(text: &str) -> Vec<String> {
    let mut expanded = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{FB00}' => expanded.push_str("ff"),
            '\u{FB01}' => expanded.push_str("fi"),
            '\u{FB02}' => expanded.push_str("fl"),
            '\u{FB03}' => expanded.push_str("ffi"),
            '\u{FB04}' => expanded.push_str("ffl"),
            '\u{FB05}' | '\u{FB06}' => expanded.push_str("st"),
            // Soft hyphen and the hyphen code points all count as '-'.
            '\u{00AD}' | '\u{2010}' | '\u{2011}' => expanded.push('-'),
            c => expanded.push(c),
        }
    }

    // Join "hyphen-\nated" across whitespace first.
    let mut joined: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    for tok in expanded.split_whitespace() {
        let tok = match pending.take() {
            Some(prefix) => {
                let starts_lower = tok.chars().next().map_or(false, |c| c.is_lowercase());
                if starts_lower {
                    format!("{prefix}{tok}")
                } else {
                    joined.push(format!("{prefix}-"));
                    tok.to_string()
                }
            }
            None => tok.to_string(),
        };
        if tok.len() > 1 && tok.ends_with('-') {
            pending = Some(tok[..tok.len() - 1].to_string());
        } else {
            joined.push(tok);
        }
    }
    if let Some(prefix) = pending {
        joined.push(prefix);
    }

    let mut words = Vec::new();
    for tok in joined {
        let mut cur = String::new();
        for ch in tok.chars() {
            if ch == '-' || ('\u{0300}'..='\u{036F}').contains(&ch) {
                continue;
            }
            if ch.is_alphanumeric() {
                cur.extend(ch.to_lowercase().map(fold_accent));
            } else if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            words.push(cur);
        }
    }
    words
}

pub fn text_similarity(reference: &str, candidate: &str) -> TextSimilarity {
    let r = normalize_words(reference);
    let c = normalize_words(candidate);
    fn intern<'a>(w: &'a str, ids: &mut HashMap<&'a str, u32>) -> u32 {
        let next = ids.len() as u32;
        *ids.entry(w).or_insert(next)
    }
    let mut ids: HashMap<&str, u32> = HashMap::new();
    let r_ids: Vec<u32> = r.iter().map(|w| intern(w, &mut ids)).collect();
    let c_ids: Vec<u32> = c.iter().map(|w| intern(w, &mut ids)).collect();
    TextSimilarity {
        reference_words: r_ids.len(),
        candidate_words: c_ids.len(),
        common_in_order: lcs_len(&r_ids, &c_ids),
    }
}

/// Length of the longest common subsequence, bit-parallel (Crochemore et al. 2001):
/// O(|a| * |b| / 64) time, O(distinct(a) * |a| / 64) memory.
pub fn lcs_len(a: &[u32], b: &[u32]) -> usize {
    let (a, b) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let m = a.len();
    if m == 0 {
        return 0;
    }
    let words = m.div_ceil(64);
    let mut masks: HashMap<u32, Vec<u64>> = HashMap::new();
    for (i, &s) in a.iter().enumerate() {
        masks.entry(s).or_insert_with(|| vec![0u64; words])[i / 64] |= 1u64 << (i % 64);
    }
    let mut v = vec![!0u64; words];
    for s in b {
        let Some(mask) = masks.get(s) else {
            continue; // V' = (V + 0) | (V & !0) = V
        };
        let mut carry = 0u64;
        for k in 0..words {
            let vk = v[k];
            let u = vk & mask[k];
            let (s1, c1) = vk.overflowing_add(u);
            let (s2, c2) = s1.overflowing_add(carry);
            carry = (c1 | c2) as u64;
            v[k] = s2 | (vk & !mask[k]);
        }
    }
    let mut zeros = 0usize;
    for (k, vk) in v.iter().enumerate() {
        let valid = if k == words - 1 && m % 64 != 0 {
            (1u64 << (m % 64)) - 1
        } else {
            !0u64
        };
        zeros += (!vk & valid).count_ones() as usize;
    }
    zeros
}

/// Outcome of comparing Ferritex's PDF with pdflatex's.
#[derive(Clone, Debug, Default)]
pub struct Fidelity {
    pub ferritex_pages: Option<usize>,
    pub pdflatex_pages: Option<usize>,
    /// `Err` explains why text was not compared (e.g. pdftotext missing).
    pub text: Option<Result<TextSimilarity, String>>,
}

impl Fidelity {
    /// Every way in which the outputs are not close, by the thresholds above, as
    /// `(cause, detail)`. Empty = close. Anything that could not be measured is listed too, so
    /// "not measured" never passes.
    pub fn shortfalls(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        match (self.ferritex_pages, self.pdflatex_pages) {
            (Some(f), Some(p)) => {
                if f.abs_diff(p) > MAX_PAGE_COUNT_DIFF {
                    out.push((CAUSE_PAGES, format!("{f} pages vs pdflatex {p}")));
                }
            }
            _ => out.push((CAUSE_PAGES, "page count not measured".to_string())),
        }
        match &self.text {
            Some(Ok(sim)) => {
                if sim.recall() < MIN_TEXT_RECALL {
                    out.push((
                        CAUSE_RECALL,
                        format!("recall {:.3} < {MIN_TEXT_RECALL}", sim.recall()),
                    ));
                }
                if sim.precision() < MIN_TEXT_PRECISION {
                    out.push((
                        CAUSE_PRECISION,
                        format!("precision {:.3} < {MIN_TEXT_PRECISION}", sim.precision()),
                    ));
                }
            }
            Some(Err(why)) => out.push((CAUSE_TEXT_UNMEASURED, why.clone())),
            None => out.push((CAUSE_TEXT_UNMEASURED, "not run".to_string())),
        }
        out
    }
}

pub const CAUSE_PAGES: &str = "page count differs from pdflatex";
pub const CAUSE_RECALL: &str = "text: pdflatex words missing";
pub const CAUSE_PRECISION: &str = "text: extra/garbled words";
pub const CAUSE_TEXT_UNMEASURED: &str = "text not compared";

/// Compare two PDFs: page counts (pdfinfo, falling back to the given counts) and text.
pub fn compare_pdfs(
    ferritex_pdf: &Path,
    pdflatex_pdf: &Path,
    ferritex_pages_fallback: Option<usize>,
    pdflatex_pages_fallback: Option<usize>,
) -> Fidelity {
    let ferritex_pages = pdfinfo_pages(ferritex_pdf).ok().or(ferritex_pages_fallback);
    let pdflatex_pages = pdfinfo_pages(pdflatex_pdf).ok().or(pdflatex_pages_fallback);
    let text = match (pdftotext(pdflatex_pdf), pdftotext(ferritex_pdf)) {
        (Ok(r), Ok(c)) => Ok(text_similarity(&r, &c)),
        (Err(e), _) => Err(format!("reference: {e}")),
        (_, Err(e)) => Err(format!("ferritex: {e}")),
    };
    Fidelity {
        ferritex_pages,
        pdflatex_pages,
        text: Some(text),
    }
}

/// A scratch directory that is removed on drop unless the user asked to keep it.
pub struct WorkDir {
    pub path: PathBuf,
    keep: bool,
}

impl WorkDir {
    /// `keep_at`: use (and keep) this directory; otherwise a fresh one under the system temp dir.
    pub fn new(label: &str, keep_at: Option<&Path>) -> std::io::Result<Self> {
        match keep_at {
            Some(p) => {
                std::fs::create_dir_all(p)?;
                Ok(Self {
                    path: p.to_path_buf(),
                    keep: true,
                })
            }
            None => {
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                let path = std::env::temp_dir().join(format!(
                    "ferritex_{label}_{}_{nanos}",
                    std::process::id()
                ));
                std::fs::create_dir_all(&path)?;
                Ok(Self { path, keep: false })
            }
        }
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

pub fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 {
        v[n / 2]
    } else {
        (v[n / 2 - 1] + v[n / 2]) / 2.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lcs_dp(a: &[u32], b: &[u32]) -> usize {
        let mut prev = vec![0usize; b.len() + 1];
        for &x in a {
            let mut cur = vec![0usize; b.len() + 1];
            for (j, &y) in b.iter().enumerate() {
                cur[j + 1] = if x == y {
                    prev[j] + 1
                } else {
                    cur[j].max(prev[j + 1])
                };
            }
            prev = cur;
        }
        prev[b.len()]
    }

    #[test]
    fn bit_parallel_lcs_matches_dynamic_programming() {
        // Deterministic LCG so the test never depends on the clock or a seed.
        let mut state = 0x2545_f491_4f6c_dd1du64;
        let mut next = |modulo: u64| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((state >> 33) % modulo) as u32
        };
        for case in 0..60 {
            let alphabet = 2 + (case % 7) as u64;
            let la = (next(200) as usize) + (case % 3) * 64;
            let lb = next(200) as usize;
            let a: Vec<u32> = (0..la).map(|_| next(alphabet)).collect();
            let b: Vec<u32> = (0..lb).map(|_| next(alphabet)).collect();
            assert_eq!(lcs_len(&a, &b), lcs_dp(&a, &b), "case {case}: {la}x{lb}");
            assert_eq!(lcs_len(&b, &a), lcs_dp(&a, &b), "case {case} swapped");
        }
        assert_eq!(lcs_len(&[], &[1, 2]), 0);
        assert_eq!(lcs_len(&[7; 130], &[7; 129]), 129);
    }

    #[test]
    fn normalization_handles_hyphenation_ligatures_and_punctuation() {
        assert_eq!(
            normalize_words("Knuth–Plass line-\nbreaking: copy-on-write \u{FB01}ne (1)"),
            vec!["knuth", "plass", "linebreaking", "copyonwrite", "fine", "1"]
        );
        // A trailing hyphen before a capitalised word is not a line-end hyphenation.
        assert_eq!(normalize_words("pre- Post"), vec!["pre", "post"]);
        // Precomposed vs. combining accents, and micro sign vs. Greek mu, compare equal.
        assert_eq!(normalize_words("Moiré Erdős 5 µs"), normalize_words("Moire\u{301} Erdo\u{30B}s 5 μs"));
        assert_eq!(normalize_words("Moiré"), vec!["moire"]);
    }

    #[test]
    fn identical_text_is_similar_and_different_text_is_reported_as_different() {
        let text = "In section 1, we analyze how localized perturbations propagate.";
        let same = text_similarity(text, text);
        assert_eq!(same.recall(), 1.0);
        assert_eq!(same.precision(), 1.0);

        // Half of the reference missing: recall drops to 0.5, precision stays 1.
        let half = text_similarity("a b c d e f g h", "a c e g");
        assert_eq!(half.common_in_order, 4);
        assert_eq!(half.recall(), 0.5);
        assert_eq!(half.precision(), 1.0);

        // Extra junk in the candidate: precision drops.
        let junk = text_similarity("a b c d", "a x b y c z d w");
        assert_eq!(junk.recall(), 1.0);
        assert_eq!(junk.precision(), 0.5);

        // Same words in another order are not "in order".
        let shuffled = text_similarity("one two three four", "four three two one");
        assert_eq!(shuffled.common_in_order, 1);
    }

    #[test]
    fn fidelity_reports_every_shortfall_and_never_passes_unmeasured_output() {
        let close = Fidelity {
            ferritex_pages: Some(3),
            pdflatex_pages: Some(3),
            text: Some(Ok(TextSimilarity {
                reference_words: 1000,
                candidate_words: 1000,
                common_in_order: 995,
            })),
        };
        assert!(close.shortfalls().is_empty());

        let pages_differ = Fidelity {
            ferritex_pages: Some(21),
            pdflatex_pages: Some(28),
            ..close.clone()
        };
        assert_eq!(
            pages_differ.shortfalls(),
            vec![(CAUSE_PAGES, "21 pages vs pdflatex 28".to_string())]
        );

        let text_differs = Fidelity {
            text: Some(Ok(TextSimilarity {
                reference_words: 1000,
                candidate_words: 2000,
                common_in_order: 900,
            })),
            ..close.clone()
        };
        let s = text_differs.shortfalls();
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!(s[0].0, CAUSE_RECALL);
        assert!(s[0].1.starts_with("recall 0.900"));
        assert_eq!(s[1].0, CAUSE_PRECISION);
        assert!(s[1].1.starts_with("precision 0.450"));

        let unmeasured = Fidelity::default();
        assert_eq!(unmeasured.shortfalls().len(), 2);
        let no_pdftotext = Fidelity {
            text: Some(Err("`pdftotext` not found on PATH".into())),
            ..close
        };
        assert_eq!(no_pdftotext.shortfalls().len(), 1);
    }

    #[test]
    fn tex_log_parsing() {
        let log = "This is pdfTeX\n./paper.tex:9: Illegal parameter number in definition of \\@title.\n<to be read again>\n";
        assert_eq!(
            first_tex_error(log).as_deref(),
            Some("./paper.tex:9: Illegal parameter number in definition of \\@title.")
        );
        let bang = "foo\n! Undefined control sequence.\nl.12 \\citet\n          {x}\n";
        assert_eq!(
            first_tex_error(bang).as_deref(),
            Some("! Undefined control sequence. [l.12 \\citet]")
        );
        assert_eq!(first_tex_error("all good\n"), None);
        assert_eq!(
            output_written_pages("Output written on bench.pdf (28 pages, 262133 bytes)."),
            Some(28)
        );
        assert_eq!(median(&[3.0, 1.0, 2.0]), 2.0);
        assert_eq!(median(&[4.0, 1.0, 2.0, 3.0]), 2.5);
    }
}
