//! Counts live heap bytes in test builds, for leak checks, and can say who holds them:
//! with `RUNE_HEAP_PROFILE=<file>` one allocation in every 256 KB is remembered with its stack.
#![allow(unsafe_code)]

use crate::memory::Allocator as Inner;
use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicIsize, Ordering};

struct Counting;

pub static LIVE: AtomicIsize = AtomicIsize::new(0);

fn size(layout: Layout) -> isize {
    isize::try_from(layout.size()).unwrap_or(isize::MAX)
}

// SAFETY: forwards to the allocator the browser uses and only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let ptr = unsafe { Inner.alloc(layout) };
        if !ptr.is_null() {
            LIVE.fetch_add(size(layout), Ordering::Relaxed);
            sample::made(ptr, layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        sample::gone(ptr);
        // SAFETY: same contract as the caller's.
        unsafe { Inner.dealloc(ptr, layout) };
        LIVE.fetch_sub(size(layout), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        sample::gone(ptr);
        // SAFETY: same contract as the caller's.
        let new = unsafe { Inner.realloc(ptr, layout, new_size) };
        if !new.is_null() {
            LIVE.fetch_add(
                isize::try_from(new_size).unwrap_or(isize::MAX) - size(layout),
                Ordering::Relaxed,
            );
            sample::made(new, new_size);
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// Bytes allocated and not yet freed, across all threads.
pub fn live_bytes() -> isize {
    LIVE.load(Ordering::SeqCst)
}

/// Writes the samples alive now and at the highest point so far to the profile's file.
pub fn write_profile() {
    sample::write();
}

mod sample {
    use std::backtrace::Backtrace;
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::fmt::Write;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    use std::sync::{Arc, Mutex, OnceLock, PoisonError};

    const EVERY: usize = 256 * 1024;
    const MARKS: usize = 1 << 20;

    type Held = (usize, Arc<Backtrace>);

    #[derive(Default)]
    struct Samples {
        live: HashMap<usize, Held>,
        total: usize,
        peak_total: usize,
        peak: Vec<Held>,
    }

    static ON: AtomicBool = AtomicBool::new(false);
    /// How many samples have an address that falls here: most freed blocks are ruled out by it.
    static AT: [AtomicU8; MARKS] = [const { AtomicU8::new(0) }; MARKS];
    static SAMPLES: OnceLock<Mutex<Samples>> = OnceLock::new();

    thread_local! {
        static LEFT: Cell<usize> = const { Cell::new(EVERY) };
        /// Set while the profiler itself allocates.
        static BUSY: Cell<bool> = const { Cell::new(false) };
    }

    fn mark(address: usize) -> &'static AtomicU8 {
        &AT[(address >> 4) % MARKS]
    }

    fn quietly(work: impl FnOnce()) {
        if BUSY.try_with(|busy| busy.replace(true)).unwrap_or(true) {
            return;
        }
        work();
        let _ = BUSY.try_with(|busy| busy.set(false));
    }

    fn samples() -> std::sync::MutexGuard<'static, Samples> {
        SAMPLES.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn start() {
        ON.store(true, Ordering::SeqCst);
    }

    #[inline]
    pub fn made(at: *mut u8, size: usize) {
        if !ON.load(Ordering::Relaxed) {
            return;
        }
        let due = LEFT.try_with(|left| match left.get().checked_sub(size) {
            Some(rest) => {
                left.set(rest);
                false
            }
            None => {
                left.set(EVERY);
                true
            }
        });
        if due != Ok(true) {
            return;
        }
        quietly(|| {
            let trace = Arc::new(Backtrace::force_capture());
            let weight = size.max(EVERY);
            let mut samples = samples();
            mark(at as usize).fetch_add(1, Ordering::SeqCst);
            samples.live.insert(at as usize, (weight, trace));
            samples.total += weight;
            if samples.total > samples.peak_total + samples.peak_total / 30 {
                samples.peak_total = samples.total;
                samples.peak = samples.live.values().cloned().collect();
            }
        });
    }

    #[inline]
    pub fn gone(at: *mut u8) {
        if !ON.load(Ordering::Relaxed) || mark(at as usize).load(Ordering::SeqCst) == 0 {
            return;
        }
        quietly(|| {
            let mut samples = samples();
            if let Some((weight, _)) = samples.live.remove(&(at as usize)) {
                mark(at as usize).fetch_sub(1, Ordering::SeqCst);
                samples.total -= weight;
            }
        });
    }

    pub fn write() {
        let Some(file) = std::env::var_os("RUNE_HEAP_PROFILE") else { return };
        quietly(|| {
            let mut out = String::new();
            let samples = samples();
            for (name, held) in [("peak", samples.peak.clone()), ("now", samples.live.values().cloned().collect())] {
                for (weight, trace) in held {
                    let _ = write!(out, "{name}\t{weight}\t");
                    for line in trace.to_string().lines() {
                        // Frames are `  12: path::of::function`; the lines between say where.
                        if let Some((number, function)) = line.trim_start().split_once(": ")
                            && number.bytes().all(|byte| byte.is_ascii_digit())
                        {
                            let _ = write!(out, "{function};");
                        }
                    }
                    out.push('\n');
                }
            }
            let _ = std::fs::write(file, out);
        });
    }
}

/// Starts remembering allocations when `RUNE_HEAP_PROFILE` asks for it.
pub fn start_profile() {
    if std::env::var_os("RUNE_HEAP_PROFILE").is_some() {
        sample::start();
    }
}
