use core::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use crate::hash::DetHasher;

#[derive(Debug)]
struct CowBlock<T, const PAGE: usize> {
    entries: [T; PAGE],
    cached_hash: OnceLock<u64>,
}

impl<T: Clone, const PAGE: usize> Clone for CowBlock<T, PAGE> {
    fn clone(&self) -> Self {
        Self {
            entries: self.entries.clone(),
            cached_hash: OnceLock::new(),
        }
    }
}

impl<T: Clone + Hash, const PAGE: usize> CowBlock<T, PAGE> {
    fn filled(default_val: &T) -> Self {
        Self {
            entries: core::array::from_fn(|_| default_val.clone()),
            cached_hash: OnceLock::new(),
        }
    }

    #[inline]
    fn block_hash(&self) -> u64 {
        *self.cached_hash.get_or_init(|| {
            let mut h = DetHasher::default();
            for item in &self.entries {
                item.hash(&mut h);
            }
            h.finish()
        })
    }
}

/// Persistent Copy-on-Write paged table (`Arc<[T; PAGE]>` blocks) with lazy per-block
/// incremental hashing.
///
/// - Cloning (`Checkpoint` creation) copies only the block pointer spine (`O(N / PAGE)`),
///   typically `< 2 microseconds`.
/// - Mutating copies at most a single `PAGE`-sized block via `Arc::make_mut`.
/// - Computing `table_hash()` re-hashes ONLY blocks dirtied since the last checkpoint.
#[derive(Clone, Debug)]
pub struct CowPageTable<T: Clone + Hash + PartialEq, const PAGE: usize = 64> {
    blocks: Vec<Arc<CowBlock<T, PAGE>>>,
    default_block: Arc<CowBlock<T, PAGE>>,
    default_val: T,
}

impl<T: Clone + Hash + PartialEq, const PAGE: usize> CowPageTable<T, PAGE> {
    pub fn new(default_val: T, initial_capacity: usize) -> Self {
        let default_block = Arc::new(CowBlock::filled(&default_val));
        let num_blocks = initial_capacity.div_ceil(PAGE);
        let blocks = vec![Arc::clone(&default_block); num_blocks];
        Self {
            blocks,
            default_block,
            default_val,
        }
    }

    #[inline]
    pub fn get(&self, index: usize) -> &T {
        let block_idx = index / PAGE;
        let offset = index % PAGE;
        match self.blocks.get(block_idx) {
            Some(b) => &b.entries[offset],
            None => &self.default_val,
        }
    }

    #[inline]
    pub fn set(&mut self, index: usize, value: T) {
        if self.get(index) == &value {
            return;
        }
        let block_idx = index / PAGE;
        let offset = index % PAGE;
        if block_idx >= self.blocks.len() {
            self.blocks
                .resize_with(block_idx + 1, || Arc::clone(&self.default_block));
        }
        let block = Arc::make_mut(&mut self.blocks[block_idx]);
        block.entries[offset] = value;
        block.cached_hash = OnceLock::new();
    }

    /// Number of allocated 64-entry blocks.
    #[inline]
    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// Number of entries covered by the allocated blocks (entries beyond read as the default).
    #[inline]
    pub fn capacity(&self) -> usize {
        self.blocks.len() * PAGE
    }

    /// Count how many blocks share the exact same `Arc` allocation between two snapshots.
    pub fn shared_blocks(&self, other: &Self) -> usize {
        self.blocks
            .iter()
            .zip(other.blocks.iter())
            .filter(|(a, b)| Arc::ptr_eq(a, b))
            .count()
    }

    /// Fast O(blocks) deterministic digest using cached per-block hashes.
    #[inline]
    pub fn table_hash(&self) -> u64 {
        // Trim trailing untouched default blocks so dynamically grown tables with
        // identical logical values produce identical hashes.
        let default_hash = self.default_block.block_hash();
        let mut effective_len = self.blocks.len();
        while effective_len > 0 {
            let b = &self.blocks[effective_len - 1];
            if Arc::ptr_eq(b, &self.default_block) || b.block_hash() == default_hash {
                effective_len -= 1;
            } else {
                break;
            }
        }
        let mut h = DetHasher::with_seed(0x517c_c1b7_2722_0a95);
        h.write_usize(effective_len);
        for b in &self.blocks[..effective_len] {
            h.write_u64(b.block_hash());
        }
        h.finish()
    }
}
