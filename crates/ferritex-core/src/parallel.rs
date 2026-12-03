//! Bounded, panic-free scoped parallelism (`std::thread::scope`) with a process-wide worker cap.
//!
//! Under tight `RLIMIT_AS` / `ulimit -u` sandboxes (or nested parallelism such as parallel PDF
//! XObject decoding calling multi-chunk PNG deflate), unbounded `Scope::spawn` calls can reserve
//! hundreds of 8 MiB stacks + allocator arenas and panic with `WouldBlock`. Every helper here:
//! 1. Reserves slots from a single process-wide `ACTIVE_WORKERS` budget (`<= 12` background threads).
//! 2. Uses a compact stack (`WORKER_STACK_SMALL = 1 MiB` for data-parallel tasks).
//! 3. Runs the first chunk on the calling thread and falls back synchronously on the calling
//!    thread whenever `Builder::spawn_scoped` returns `Err(_)`, so thread-creation failures never panic.

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicUsize, Ordering};

/// Default stack size (1 MiB) for data-parallel compression, PDF, SVG, and SyncTeX workers.
pub const WORKER_STACK_SMALL: usize = 1 << 20;

#[cfg(not(target_arch = "wasm32"))]
static ACTIVE_WORKERS: AtomicUsize = AtomicUsize::new(0);

#[cfg(not(target_arch = "wasm32"))]
#[inline]
fn max_process_workers() -> usize {
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(12)
}

/// RAII guard releasing reserved background worker slots when a parallel scope finishes.
pub struct ThreadReservation {
    #[cfg(not(target_arch = "wasm32"))]
    count: usize,
}

impl ThreadReservation {
    #[inline]
    pub fn count(&self) -> usize {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.count
        }
        #[cfg(target_arch = "wasm32")]
        {
            0
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for ThreadReservation {
    #[inline]
    fn drop(&mut self) {
        if self.count > 0 {
            ACTIVE_WORKERS.fetch_sub(self.count, Ordering::Relaxed);
        }
    }
}

/// Reserve up to `wanted_bg` background worker threads from the process-wide budget.
#[inline]
pub fn reserve_worker_threads(wanted_bg: usize) -> ThreadReservation {
    #[cfg(not(target_arch = "wasm32"))]
    {
        if wanted_bg == 0 {
            return ThreadReservation { count: 0 };
        }
        let cap = max_process_workers();
        let mut cur = ACTIVE_WORKERS.load(Ordering::Relaxed);
        loop {
            let avail = cap.saturating_sub(cur);
            let grant = wanted_bg.min(avail);
            if grant == 0 {
                return ThreadReservation { count: 0 };
            }
            match ACTIVE_WORKERS.compare_exchange_weak(
                cur,
                cur + grant,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => return ThreadReservation { count: grant },
                Err(actual) => cur = actual,
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = wanted_bg;
        ThreadReservation {}
    }
}

/// Split `items` into up to `max_total_workers` contiguous chunks (`chunk 0` on the calling thread,
/// `1..W` on budgeted background threads) and return the per-chunk results in deterministic order.
pub fn par_chunks<T, R, F>(
    items: &[T],
    max_total_workers: usize,
    stack_bytes: usize,
    f: F,
) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(usize, &[T]) -> R + Sync,
{
    if items.is_empty() {
        return Vec::new();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let desired_total = max_total_workers.min(items.len());
        if desired_total >= 2 {
            let guard = reserve_worker_threads(desired_total - 1);
            let total_workers = 1 + guard.count();
            if total_workers >= 2 {
                let chunk_sz = items.len().div_ceil(total_workers);
                let chunks: Vec<(usize, &[T])> = items
                    .chunks(chunk_sz)
                    .enumerate()
                    .map(|(ci, c)| (ci * chunk_sz, c))
                    .collect();
                if chunks.len() >= 2 {
                    let f_ref = &f;
                    return std::thread::scope(|sc| {
                        let mut handles = Vec::with_capacity(chunks.len() - 1);
                        let mut fallbacks = Vec::new();
                        for &(base_idx, chunk) in &chunks[1..] {
                            match std::thread::Builder::new()
                                .stack_size(stack_bytes)
                                .spawn_scoped(sc, move || f_ref(base_idx, chunk))
                            {
                                Ok(h) => handles.push(Some(h)),
                                Err(_) => {
                                    handles.push(None);
                                    fallbacks.push((base_idx, chunk));
                                }
                            }
                        }
                        let mut out = Vec::with_capacity(chunks.len());
                        out.push(f_ref(chunks[0].0, chunks[0].1));
                        let mut fb_iter = fallbacks
                            .into_iter()
                            .map(|(bi, ch)| f_ref(bi, ch))
                            .collect::<Vec<_>>()
                            .into_iter();
                        for h_opt in handles {
                            match h_opt {
                                Some(h) => out.push(h.join().expect("par_chunks worker panicked")),
                                None => out.push(fb_iter.next().expect("fallback result")),
                            }
                        }
                        out
                    });
                }
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (max_total_workers, stack_bytes);
    vec![f(0, items)]
}

/// Work-stealing map over `items`, preserving deterministic `0..items.len()` output order.
pub fn par_work_steal<T, R, F>(
    items: &[T],
    max_total_workers: usize,
    stack_bytes: usize,
    f: F,
) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    if items.is_empty() {
        return Vec::new();
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let desired_total = max_total_workers.min(items.len());
        if desired_total >= 2 {
            let guard = reserve_worker_threads(desired_total - 1);
            let bg = guard.count();
            if bg >= 1 {
                let next_idx = AtomicUsize::new(0);
                let slots: Vec<std::sync::Mutex<Option<R>>> =
                    (0..items.len()).map(|_| std::sync::Mutex::new(None)).collect();
                let next_ref = &next_idx;
                let slots_ref = &slots;
                let f_ref = &f;
                std::thread::scope(|sc| {
                    for _ in 0..bg {
                        let _ = std::thread::Builder::new()
                            .stack_size(stack_bytes)
                            .spawn_scoped(sc, move || loop {
                                let i = next_ref.fetch_add(1, Ordering::Relaxed);
                                if i >= items.len() {
                                    break;
                                }
                                let val = f_ref(&items[i]);
                                *slots_ref[i].lock().unwrap() = Some(val);
                            });
                    }
                    loop {
                        let i = next_ref.fetch_add(1, Ordering::Relaxed);
                        if i >= items.len() {
                            break;
                        }
                        let val = f_ref(&items[i]);
                        *slots_ref[i].lock().unwrap() = Some(val);
                    }
                });
                return slots
                    .into_iter()
                    .map(|m| m.into_inner().unwrap().expect("every item evaluated"))
                    .collect();
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (max_total_workers, stack_bytes);
    items.iter().map(&f).collect()
}

/// Execute `fa` on the calling thread and `fb` on 1 budgeted background thread (falling back
/// synchronously if the process worker cap is full or thread creation fails).
pub fn par_join<A, B, FA, FB>(stack_bytes: usize, fa: FA, fb: FB) -> (A, B)
where
    A: Send,
    B: Send,
    FA: FnOnce() -> A,
    FB: FnOnce() -> B + Send,
{
    #[cfg(not(target_arch = "wasm32"))]
    {
        let guard = reserve_worker_threads(1);
        if guard.count() == 1 {
            let fb_slot = std::sync::Mutex::new(Some(fb));
            let fb_ref = &fb_slot;
            return std::thread::scope(|sc| {
                let spawned = std::thread::Builder::new()
                    .stack_size(stack_bytes)
                    .spawn_scoped(sc, move || {
                        let f = fb_ref.lock().unwrap().take().expect("fb present");
                        f()
                    });
                match spawned {
                    Ok(h) => {
                        let a = fa();
                        let b = h.join().expect("par_join worker panicked");
                        (a, b)
                    }
                    Err(_) => {
                        let a = fa();
                        let f = fb_slot.lock().unwrap().take().expect("fb unconsumed on Err");
                        (a, f())
                    }
                }
            });
        }
    }
    #[cfg(target_arch = "wasm32")]
    let _ = stack_bytes;
    (fa(), fb())
}
