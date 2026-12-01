use core::hash::{Hash, Hasher};

/// Platform-independent deterministic hasher (64-bit SplitMix/FNV hybrid)
/// safe across x86_64 and wasm32-unknown-unknown.
#[derive(Clone, Debug)]
pub struct DetHasher {
    state: u64,
}

impl Default for DetHasher {
    fn default() -> Self {
        Self::with_seed(0x9e37_79b9_7f4a_7c15)
    }
}

impl DetHasher {
    #[inline]
    pub const fn with_seed(seed: u64) -> Self {
        Self { state: seed }
    }

    #[inline]
    fn mix(mut x: u64) -> u64 {
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
}

impl Hasher for DetHasher {
    #[inline]
    fn finish(&self) -> u64 {
        Self::mix(self.state)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.state;
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            let k = u64::from_le_bytes([
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]);
            h = Self::mix(h ^ k);
        }
        let rem = chunks.remainder();
        if !rem.is_empty() {
            let mut tail = 0u64;
            for (i, &b) in rem.iter().enumerate() {
                tail |= (b as u64) << (i * 8);
            }
            h = Self::mix(h ^ tail ^ ((rem.len() as u64) << 56));
        }
        self.state = h.wrapping_add(bytes.len() as u64);
    }

    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.state = Self::mix(self.state ^ i);
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.write_u64(i as u32 as u64);
    }

    #[inline]
    fn write_usize(&mut self, i: usize) {
        // Normalize to u64 so 32-bit WASM and 64-bit native produce identical digests.
        self.write_u64(i as u64);
    }
}

#[inline]
pub fn det_hash64<T: Hash + ?Sized>(val: &T) -> u64 {
    let mut h = DetHasher::default();
    val.hash(&mut h);
    h.finish()
}

#[inline]
pub fn det_hash128<T: Hash + ?Sized>(val: &T) -> u128 {
    let mut h1 = DetHasher::with_seed(0x9e37_79b9_7f4a_7c15);
    let mut h2 = DetHasher::with_seed(0xc2b2_ae3d_27d4_eb4f);
    val.hash(&mut h1);
    val.hash(&mut h2);
    ((h1.finish() as u128) << 64) | (h2.finish() as u128)
}
