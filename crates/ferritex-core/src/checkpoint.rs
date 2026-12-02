use core::hash::Hash;

use crate::eqtb::Eqtb;
use crate::hash::det_hash128;

/// Immutable Copy-on-Write continuation checkpoint captured at `\begin{document}`
/// (`after_page == 0`) and immediately after every `\shipout` (`after_page >= 1`).
#[derive(Clone, Debug)]
pub struct Checkpoint<C: Clone + Hash> {
    /// `0` for preamble (`\begin{document}`), `p >= 1` after shipping 1-based Page `p`.
    pub after_page: usize,
    /// Earliest byte offset in the main source file from which execution can safely
    /// resume to reproduce everything after `after_page`.
    pub safe_resume_byte_offset: u32,
    /// 1-based source line at `safe_resume_byte_offset`.
    pub line: u32,
    /// Copy-on-Write `Eqtb` snapshot.
    pub eqtb: Eqtb,
    /// Engine carryover payload (e.g., remaining lines of a paragraph split across a page break).
    pub carryover: C,
    /// Combined 128-bit deterministic state fingerprint (`Eqtb` + `carryover`).
    pub state_hash: u128,
}

impl<C: Clone + Hash> Checkpoint<C> {
    pub fn capture(
        after_page: usize,
        safe_resume_byte_offset: u32,
        line: u32,
        eqtb: &Eqtb,
        carryover: C,
    ) -> Self {
        let eqtb_cloned = eqtb.clone();
        let state_hash = Self::compute_hash(&eqtb_cloned, &carryover);
        Self {
            after_page,
            safe_resume_byte_offset,
            line,
            eqtb: eqtb_cloned,
            carryover,
            state_hash,
        }
    }

    #[inline]
    pub fn compute_hash(eqtb: &Eqtb, carryover: &C) -> u128 {
        crate::span::hash_without_span_offsets(|| {
            let eq_h = eqtb.state_hash();
            let co_h = det_hash128(carryover);
            det_hash128(&(eq_h, co_h))
        })
    }
}

/// Timeline of checkpoints enabling `O(log P)` rollback and deterministic early cutoff.
#[derive(Clone, Debug, Default)]
pub struct CheckpointTimeline<C: Clone + Hash> {
    /// Entry 0 is preamble (`after_page == 0`), entries `1..=P` are after Pages `1..=P`.
    checkpoints: Vec<Checkpoint<C>>,
}

impl<C: Clone + Hash> CheckpointTimeline<C> {
    pub fn new() -> Self {
        Self {
            checkpoints: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.checkpoints.clear();
    }

    pub fn push(&mut self, cp: Checkpoint<C>) {
        if let Some(last) = self.checkpoints.last_mut() {
            if last.after_page == cp.after_page {
                *last = cp;
                return;
            }
        }
        self.checkpoints.push(cp);
    }

    /// Mutable access (e.g. to shift source spans in reused checkpoints after an edit).
    pub fn checkpoints_mut(&mut self) -> &mut [Checkpoint<C>] {
        &mut self.checkpoints
    }

    pub fn checkpoints(&self) -> &[Checkpoint<C>] {
        &self.checkpoints
    }

    pub fn page_checkpoint(&self, after_page: usize) -> Option<&Checkpoint<C>> {
        self.checkpoints.iter().find(|c| c.after_page == after_page)
    }

    /// Find the latest checkpoint whose `safe_resume_byte_offset <= edit_start`.
    pub fn best_checkpoint_before(&self, edit_start: u32) -> Option<&Checkpoint<C>> {
        // Binary search / reverse scan (monotonic in safe_resume_byte_offset)
        let idx = self
            .checkpoints
            .partition_point(|cp| cp.safe_resume_byte_offset <= edit_start);
        if idx == 0 {
            None
        } else {
            Some(&self.checkpoints[idx - 1])
        }
    }

    /// Check if newly compiled page `after_page` converged to the exact same post-edit
    /// source byte offset and `state_hash` as the prior run's checkpoint, allowing
    /// compilation of all remaining pages (`after_page + 1 ..= P`) to be skipped!
    pub fn matches_early_cutoff(
        &self,
        old_after_page: usize,
        new_safe_resume_offset: u32,
        byte_delta: isize,
        new_state_hash: u128,
    ) -> bool {
        let Some(old_cp) = self.page_checkpoint(old_after_page) else {
            return false;
        };
        let expected_new_offset = (old_cp.safe_resume_byte_offset as isize) + byte_delta;
        if expected_new_offset < 0 || (new_safe_resume_offset as isize) != expected_new_offset {
            return false;
        }
        old_cp.state_hash == new_state_hash
    }

    /// Splice newly generated checkpoints `[resume_after_page + 1 ..= cutoff_old_after_page]`
    /// into the timeline and shift untouched downstream checkpoints' byte offsets by `byte_delta`
    /// so future incremental edits anywhere in the document remain exact.
    pub fn splice_with_cutoff(
        &mut self,
        resumed_after_page: usize,
        new_page_checkpoints: Vec<Checkpoint<C>>,
        cutoff_matched_old_page: Option<usize>,
        byte_delta: isize,
        line_delta: i32,
    ) {
        let prefix_len = self
            .checkpoints
            .iter()
            .position(|c| c.after_page > resumed_after_page)
            .unwrap_or(self.checkpoints.len());

        let mut tail: Vec<Checkpoint<C>> = Vec::new();
        if let Some(matched_old_page) = cutoff_matched_old_page {
            let new_last_page = new_page_checkpoints
                .last()
                .map(|c| c.after_page)
                .unwrap_or(resumed_after_page);
            let page_delta = (new_last_page as isize) - (matched_old_page as isize);

            for mut old_cp in self.checkpoints.drain(prefix_len..) {
                if old_cp.after_page > matched_old_page {
                    old_cp.after_page = ((old_cp.after_page as isize) + page_delta) as usize;
                    old_cp.safe_resume_byte_offset =
                        ((old_cp.safe_resume_byte_offset as isize) + byte_delta).max(0) as u32;
                    old_cp.line = ((old_cp.line as i32) + line_delta).max(1) as u32;
                    tail.push(old_cp);
                }
            }
        } else {
            self.checkpoints.truncate(prefix_len);
        }

        self.checkpoints.extend(new_page_checkpoints);
        self.checkpoints.extend(tail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eqtb::DimenReg;
    use crate::scaled::Scaled;

    #[test]
    fn cow_eqtb_shares_blocks_and_restores_groups() {
        let mut eqtb = Eqtb::new();
        let snap0 = eqtb.clone();
        let (shared, total) = eqtb.shared_cow_blocks(&snap0);
        assert_eq!(shared, total);
        assert_eq!(eqtb.state_hash(), snap0.state_hash());

        eqtb.begin_group();
        eqtb.set_dimen(DimenReg::HSIZE, Scaled::from_pt_int(420), false);
        assert_ne!(eqtb.state_hash(), snap0.state_hash());
        let (shared_dirty, _) = eqtb.shared_cow_blocks(&snap0);
        // Only 1 block in `dimens` and 1 block of its level table were mutated.
        assert_eq!(shared_dirty, total - 2);

        assert!(eqtb.end_group());
        assert_eq!(eqtb.dimen(DimenReg::HSIZE), snap0.dimen(DimenReg::HSIZE));
        assert_eq!(eqtb.state_hash(), snap0.state_hash());
    }

    #[test]
    fn timeline_rollback_and_early_cutoff_splice() {
        let mut tl = CheckpointTimeline::<u64>::new();
        let mut eq = Eqtb::new();
        tl.push(Checkpoint::capture(0, 100, 10, &eq, 0));
        eq.set_count(0, 2, true);
        tl.push(Checkpoint::capture(1, 500, 40, &eq, 0));
        eq.set_count(0, 3, true);
        tl.push(Checkpoint::capture(2, 900, 75, &eq, 0));
        eq.set_count(0, 4, true);
        tl.push(Checkpoint::capture(3, 1300, 110, &eq, 0));

        // Edit at byte 620 (inside Page 2) adding +5 bytes
        let resume = tl.best_checkpoint_before(620).unwrap();
        assert_eq!(resume.after_page, 1);

        // Simulate recompiling Page 2 where state at end of Page 2 matches prior Page 2
        let mut eq_re = resume.eqtb.clone();
        eq_re.set_count(0, 3, true);
        let new_cp2 = Checkpoint::capture(2, 905, 75, &eq_re, 0);
        assert!(tl.matches_early_cutoff(2, new_cp2.safe_resume_byte_offset, 5, new_cp2.state_hash));

        tl.splice_with_cutoff(1, vec![new_cp2], Some(2), 5, 0);
        // Downstream Page 3 checkpoint should have shifted from 1300 -> 1305!
        assert_eq!(tl.page_checkpoint(3).unwrap().safe_resume_byte_offset, 1305);
    }
}
