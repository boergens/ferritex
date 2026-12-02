//! `.rtexfmt` robustness against corrupt files, on a real format dumped from TeX Live's
//! `plain.tex` through the INITEX path.
//!
//! Deterministic truncations, bit flips and 4-byte overwrites of the payload are tried twice:
//! as is (the checksum must refuse every one) and with the header resealed, so that the
//! payload decoder and validator see them. Every resealed mutant must load or fail with an
//! error, never allocate more than 256 MiB at once, and a mutant that loads must compile a
//! document without panicking or hanging.
#![cfg(not(target_arch = "wasm32"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use ferritex_core::format::reseal_format_bytes;
use ferritex_core::FormatSnapshot;
use ferritex_layout::IncrementalEngine;
use ferritex_vfs::native::NativeVfs;
use ferritex_vfs::VirtualFileSystem;

/// Allocations above this size are refused (the process then aborts, failing the test)
/// instead of letting a corrupt count reserve gigabytes.
const MAX_ALLOCATION: usize = 256 << 20;
static BIGGEST: AtomicUsize = AtomicUsize::new(0);

struct CappedAlloc;

unsafe impl GlobalAlloc for CappedAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        BIGGEST.fetch_max(layout.size(), Ordering::Relaxed);
        if layout.size() > MAX_ALLOCATION {
            return std::ptr::null_mut();
        }
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        BIGGEST.fetch_max(layout.size(), Ordering::Relaxed);
        if layout.size() > MAX_ALLOCATION {
            return std::ptr::null_mut();
        }
        System.alloc_zeroed(layout)
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        BIGGEST.fetch_max(new_size, Ordering::Relaxed);
        if new_size > MAX_ALLOCATION {
            return std::ptr::null_mut();
        }
        System.realloc(ptr, layout, new_size)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout)
    }
}

#[global_allocator]
static ALLOC: CappedAlloc = CappedAlloc;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const HEADER: usize = 24;
const DOC: &[u8] = br"\centerline{\bf Mutated format}
\medskip
Hyphenation of representative paragraphs exercises the patterns and exceptions,
$$\sum_{k=1}^n k = {n(n+1)\over 2}$$
\halign{#\hfil&\quad#\cr a&b\cr}
\bye
";

/// Load `bytes` as a format and compile `DOC` with it on a separate thread; panics if that
/// thread panics or takes longer than a minute.
fn compile_with(bytes: Vec<u8>) {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let vfs = NativeVfs::new(".");
        let snap = FormatSnapshot::from_bytes(&bytes).expect("accepted before");
        let mut engine = IncrementalEngine::from_format(snap, &vfs);
        let upd = engine.compile_cold(DOC, &vfs);
        let _ = tx.send(upd.diagnostics.len());
    });
    match rx.recv_timeout(Duration::from_secs(60)) {
        Ok(_) => {}
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("compile with a mutated format hung"),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            panic!("compile with a mutated format panicked")
        }
    }
}

#[test]
fn mutated_plain_formats_load_or_fail_cleanly() {
    let vfs = NativeVfs::new(".");
    let plain_src = vfs.read_file("plain.tex").expect("plain.tex from TeX Live");
    let (snap, _) = IncrementalEngine::dump_initex_format("plain", &plain_src, &vfs).unwrap();
    let good = snap.to_bytes();
    FormatSnapshot::from_bytes(&good).expect("pristine format loads");
    compile_with(good.clone());

    let payload_len = good.len() - HEADER;
    let mut rng = Rng(0x00c0_ffee_f00d_5eed);
    let (mut accepted, mut compiled) = (0usize, 0usize);
    for iter in 0..400 {
        let mut v = good.clone();
        match iter % 5 {
            0 => v.truncate(HEADER + rng.below(payload_len)),
            1 | 2 => {
                for _ in 0..1 + rng.below(3) {
                    let p = HEADER + rng.below(payload_len);
                    v[p] ^= 1 << rng.below(8);
                }
            }
            3 => {
                // Bias toward the start, where the counts and lengths live.
                let p = HEADER + rng.below(payload_len.min(4096) - 4);
                let pats = [
                    [0xff; 4],
                    [0xf0, 0xff, 0xff, 0x7f],
                    [0, 0, 0, 0x80],
                    [1, 0, 0, 0],
                ];
                v[p..p + 4].copy_from_slice(&pats[rng.below(pats.len())]);
            }
            _ => {
                let p = HEADER + rng.below(payload_len - 4);
                v[p..p + 4].copy_from_slice(&rng.next().to_le_bytes()[..4]);
            }
        }
        if v != good {
            assert!(
                FormatSnapshot::from_bytes(&v).is_err(),
                "checksum missed mutant {iter}"
            );
        }
        reseal_format_bytes(&mut v);
        if FormatSnapshot::from_bytes(&v).is_ok() {
            accepted += 1;
            if compiled < 40 {
                compiled += 1;
                compile_with(v);
            }
        }
    }
    let biggest = BIGGEST.load(Ordering::Relaxed);
    eprintln!(
        "{accepted} of 400 resealed mutants loaded, {compiled} compiled; largest allocation \
         {biggest} bytes"
    );
    assert!(
        biggest <= MAX_ALLOCATION,
        "largest allocation {biggest} bytes"
    );
    // Value-only changes (register contents, characters) legitimately load.
    assert!(accepted > 0 && accepted < 400, "accepted {accepted}");
}
