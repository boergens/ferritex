//! TeX's capacity limits and the run budgets of an embedding (server, wasm).
//!
//! TeX stops with "TeX capacity exceeded, sorry [<what>=<n>]" (tex.web §94 `overflow`) when one
//! of its fixed-size arrays fills up; TeX Live sets the sizes in texmf.cnf. Ferritex keeps the
//! same limits (with TeX Live's defaults) so that runaway input ends the run instead of eating
//! memory or overflowing the native stack.

/// Capacity limits and budgets of one run. The defaults are TeX Live's (texmf.cnf).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResourceLimits {
    /// Input stack entries: token lists being read plus open files (`stack_size`,
    /// "input stack size").
    pub stack_size: usize,
    /// Files open at once, `\scantokens` pseudo-files included (`max_in_open`, "text input
    /// levels").
    pub max_in_open: usize,
    /// Nested expansions (TeX Live's `expand_depth`, "expansion depth").
    pub expand_depth: usize,
    /// Save stack entries (`save_size`, "save size").
    pub save_size: usize,
    /// Tokens held by the input stack at once, Ferritex's stand-in for TeX's `main_memory`
    /// ("main memory size"). A token takes one memory word in TeX.
    pub main_memory: usize,
    /// Native stack bytes the VM may use below the point where it was created. Recursive
    /// paths (expansion, math lists, nested boxes) stop with a capacity error past this, so
    /// the thread running the engine needs a somewhat larger stack.
    pub native_stack_bytes: usize,
    /// Step budget: token lists and files pushed onto the input stack (`None`: unlimited).
    /// Exceeding it stops the run with "interrupted: step limit reached".
    pub max_steps: Option<u64>,
    /// Wall-clock budget in milliseconds (`None`: unlimited; not available on wasm).
    pub max_millis: Option<u64>,
}

/// TeX Live's `main_memory` (texmf.cnf).
pub const DEFAULT_MAIN_MEMORY: usize = 5_000_000;

/// Stack size for threads that run the engine (CLI, server). TeX Live's expansion depth of
/// 10000 needs about 12 MiB; nested boxes and math lists are bounded by the 255 grouping levels.
pub const ENGINE_THREAD_STACK: usize = 64 << 20;

impl Default for ResourceLimits {
    /// TeX Live's limits, no budget, and a native stack guard that is safe on a thread with
    /// the usual 8 MiB main-thread stack.
    fn default() -> Self {
        Self {
            stack_size: 10_000,
            max_in_open: 15,
            expand_depth: 10_000,
            save_size: ferritex_core::eqtb::DEFAULT_SAVE_SIZE,
            main_memory: DEFAULT_MAIN_MEMORY,
            native_stack_bytes: 0,
            max_steps: None,
            max_millis: None,
        }
        .with_thread_stack(8 << 20)
    }
}

impl ResourceLimits {
    /// Size the native stack guard for an engine running on a thread with `thread_stack`
    /// bytes of stack (three quarters of it; the rest is headroom for the frames above the VM
    /// and below the last guard check).
    pub fn with_thread_stack(mut self, thread_stack: usize) -> Self {
        self.native_stack_bytes = thread_stack / 4 * 3;
        self
    }
}

/// How the run stopped early, if it did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunStop {
    /// A capacity limit was exceeded (`what`, `size`), like TeX's `overflow`.
    Capacity(&'static str, usize),
    /// The step or time budget ran out.
    Interrupted(&'static str),
}

/// Bookkeeping for the limits, owned by the VM.
#[derive(Clone, Debug)]
pub(crate) struct RunGuard {
    pub limits: ResourceLimits,
    /// Set when the run was stopped; the VM then reads no more input.
    pub stop: Option<RunStop>,
    pub steps: u64,
    /// Current nesting of `expand` calls.
    pub expand_depth: usize,
    /// Current nesting of math lists and braced math groups (they are groups in TeX).
    pub math_depth: u32,
    /// Running count of tokens in the token-list frames of the input stack. It may only
    /// over-estimate (frames dropped without accounting); it is recounted before an error.
    pub input_tokens: usize,
    /// Address near the bottom of the VM's native stack usage.
    pub stack_base: usize,
    #[cfg(not(target_arch = "wasm32"))]
    pub deadline: Option<std::time::Instant>,
}

impl RunGuard {
    pub fn new() -> Self {
        Self {
            limits: ResourceLimits::default(),
            stop: None,
            steps: 0,
            expand_depth: 0,
            math_depth: 0,
            input_tokens: 0,
            stack_base: stack_address(),
            #[cfg(not(target_arch = "wasm32"))]
            deadline: None,
        }
    }

    /// True when the native stack below `stack_base` is used up to the configured limit.
    #[inline(always)]
    pub fn native_stack_exhausted(&self) -> bool {
        self.stack_base.abs_diff(stack_address()) > self.limits.native_stack_bytes
    }
}

/// Approximate current native stack pointer.
#[inline(always)]
pub(crate) fn stack_address() -> usize {
    let probe = 0u8;
    core::hint::black_box(&probe) as *const u8 as usize
}
