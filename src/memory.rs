//! The browser's memory allocator. Pages and scripts make millions of small, short-lived blocks,
//! which the system heap is slow at.
//!
//! Blocks up to [`SMALL_MAX`] bytes come from spans: aligned pieces of memory cut into blocks of
//! one size. A span belongs to the thread that made it, which takes and returns blocks without any
//! lock. Another thread returns a block by pushing it on the span's `remote` list, which the owner
//! collects when it runs out. Larger blocks go to the system. Empty spans are given back, but for a
//! few kept to be used again.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

const SPAN: usize = 64 * 1024;
const SMALL_MAX: usize = 1024;
const CLASSES: usize = 32;
/// Where the blocks of a span start.
const FIRST: usize = 128;
/// Empty spans kept for reuse, 8 MB of them.
const SPARE_MAX: usize = 128;
/// Full spans looked at for returned blocks before a new span is made.
const LOOKED_AT: usize = 8;

const _: () = assert!(size_of::<Span>() <= FIRST && FIRST.is_multiple_of(16));

/// The size class of a block: steps of 16 bytes up to 256, 32 up to 512 and 64 up to 1024.
#[inline(always)]
const fn class_of(size: usize) -> usize {
    match size {
        0 => 0,
        1..=256 => (size - 1) / 16,
        257..=512 => 16 + (size - 257) / 32,
        _ => 24 + (size - 513) / 64,
    }
}

const fn block_size(class: usize) -> usize {
    match class {
        0..=15 => (class + 1) * 16,
        16..=23 => 256 + (class - 15) * 32,
        _ => 512 + (class - 23) * 64,
    }
}

#[inline(always)]
fn is_small(layout: Layout) -> bool {
    layout.size() <= SMALL_MAX && layout.align() <= 16
}

/// A free block holds the next one.
struct Block {
    next: *mut Block,
}

struct Span {
    /// Blocks returned by threads that do not own the span.
    remote: AtomicPtr<Block>,
    /// The address of the heap that owns the span; 0 when its thread has ended.
    owner: AtomicUsize,
    // Only the owner uses what follows.
    free: *mut Block,
    next: *mut Span,
    previous: *mut Span,
    /// Blocks handed out, counting those on `remote`.
    used: u32,
    /// Where the part never handed out starts.
    fresh: u32,
    class: u32,
    full: bool,
}

/// The span a block lies in.
#[inline(always)]
fn span_of(block: *mut u8) -> *mut Span {
    block.map_addr(|address| address & !(SPAN - 1)).cast()
}

/// A doubly linked list of spans.
struct List {
    head: *mut Span,
    tail: *mut Span,
}

impl List {
    const EMPTY: List = List { head: null_mut(), tail: null_mut() };

    /// SAFETY: `span` is alive, owned by the caller and in no list.
    unsafe fn push_back(&mut self, span: *mut Span) {
        unsafe {
            (*span).next = null_mut();
            (*span).previous = self.tail;
            if self.tail.is_null() { self.head = span } else { (*self.tail).next = span }
        }
        self.tail = span;
    }

    /// SAFETY: `span` is in this list.
    unsafe fn remove(&mut self, span: *mut Span) {
        unsafe {
            let (previous, next) = ((*span).previous, (*span).next);
            if previous.is_null() { self.head = next } else { (*previous).next = next }
            if next.is_null() { self.tail = previous } else { (*next).previous = previous }
        }
    }
}

/// One thread's spans.
struct Heap {
    /// Spans to take blocks from, the one in use first.
    open: [List; CLASSES],
    /// Spans that had no block left when last looked at.
    full: [List; CLASSES],
}

/// Spans no heap owns. The pointers are only used under the lock.
struct Shared {
    /// Empty spans, linked by `next`.
    spare: *mut Span,
    spares: usize,
    /// Spans whose thread ended while blocks of them were in use.
    left: [*mut Span; CLASSES],
}

// SAFETY: spans in here belong to whoever holds the lock.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Send for Heap {}

static SHARED: Mutex<Shared> = Mutex::new(Shared { spare: null_mut(), spares: 0, left: [null_mut(); CLASSES] });

/// Serves allocations of a thread whose own heap is gone already. Locked before `SHARED`.
static LATE: Mutex<Heap> = Mutex::new(Heap::EMPTY);

thread_local! {
    static HEAP: Local = const { Local(UnsafeCell::new(Heap::EMPTY)) };
}

/// A thread's heap, given up when the thread ends.
struct Local(UnsafeCell<Heap>);

impl Drop for Local {
    fn drop(&mut self) {
        self.0.get_mut().leave();
    }
}

fn shared() -> MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(windows)]
mod pages {
    use super::SPAN;
    use std::ffi::c_void;

    const COMMIT_AND_RESERVE: u32 = 0x3000;
    const RELEASE: u32 = 0x8000;
    const READ_WRITE: u32 = 4;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(address: *mut c_void, size: usize, kind: u32, protect: u32) -> *mut c_void;
        fn VirtualFree(address: *mut c_void, size: usize, kind: u32) -> i32;
    }

    /// Windows places every mapping at a multiple of 64 KB, which is what a span needs.
    pub fn map() -> *mut u8 {
        // SAFETY: asks for new memory anywhere.
        unsafe { VirtualAlloc(std::ptr::null_mut(), SPAN, COMMIT_AND_RESERVE, READ_WRITE).cast() }
    }

    /// SAFETY: `span` came from `map` and nothing refers to it.
    pub unsafe fn unmap(span: *mut u8) {
        unsafe { VirtualFree(span.cast(), 0, RELEASE) };
    }
}

#[cfg(not(windows))]
mod pages {
    use super::{GlobalAlloc, Layout, SPAN, System};

    const LAYOUT: Layout = match Layout::from_size_align(SPAN, SPAN) {
        Ok(layout) => layout,
        Err(_) => panic!("span layout"),
    };

    pub fn map() -> *mut u8 {
        // SAFETY: the layout is not empty.
        unsafe { System.alloc(LAYOUT) }
    }

    /// SAFETY: `span` came from `map` and nothing refers to it.
    pub unsafe fn unmap(span: *mut u8) {
        unsafe { System.dealloc(span, LAYOUT) };
    }
}

impl Shared {
    /// A span for blocks of `class`, owned by no heap yet: one left behind or an empty one. Null
    /// when the system has no memory.
    fn take(&mut self, class: usize) -> *mut Span {
        let left = self.left[class];
        if !left.is_null() {
            // SAFETY: spans in the list are alive and ours under the lock.
            self.left[class] = unsafe { (*left).next };
            return left;
        }
        let span = if self.spare.is_null() {
            pages::map().cast::<Span>()
        } else {
            let span = self.spare;
            // SAFETY: as above.
            self.spare = unsafe { (*span).next };
            self.spares -= 1;
            span
        };
        if !span.is_null() {
            // SAFETY: a whole span of memory nothing else refers to.
            unsafe {
                span.write(Span {
                    remote: AtomicPtr::new(null_mut()),
                    owner: AtomicUsize::new(0),
                    free: null_mut(),
                    next: null_mut(),
                    previous: null_mut(),
                    used: 0,
                    fresh: FIRST as u32,
                    class: class as u32,
                    full: false,
                });
            }
        }
        span
    }

    /// Takes back an empty span. Returns it when there are enough: it is to be unmapped.
    ///
    /// SAFETY: no block of `span` is in use and no list holds it.
    unsafe fn give(&mut self, span: *mut Span) -> *mut Span {
        if self.spares == SPARE_MAX {
            return span;
        }
        unsafe { (*span).next = self.spare };
        self.spare = span;
        self.spares += 1;
        null_mut()
    }
}

/// Moves the blocks other threads returned to the span's own list. Returns whether there were any.
///
/// SAFETY: the caller owns `span`.
unsafe fn collect(span: *mut Span) -> bool {
    unsafe {
        if (*span).remote.load(Ordering::Relaxed).is_null() {
            return false;
        }
        let mut block = (*span).remote.swap(null_mut(), Ordering::Acquire);
        while !block.is_null() {
            let next = (*block).next;
            (*block).next = (*span).free;
            (*span).free = block;
            (*span).used -= 1;
            block = next;
        }
    }
    true
}

/// Returns a block to a span of another heap.
///
/// SAFETY: `block` is a block of `span` nothing refers to any more. Until the exchange succeeds it
/// counts as used, so the span stays; afterwards the span is not touched.
#[cold]
unsafe fn free_remote(span: *mut Span, block: *mut Block) {
    unsafe {
        let mut head = (*span).remote.load(Ordering::Relaxed);
        loop {
            (*block).next = head;
            match (*span).remote.compare_exchange_weak(head, block, Ordering::Release, Ordering::Relaxed) {
                Ok(_) => return,
                Err(now) => head = now,
            }
        }
    }
}

impl Heap {
    const EMPTY: Heap = Heap { open: [List::EMPTY; CLASSES], full: [List::EMPTY; CLASSES] };

    #[inline(always)]
    fn id(&self) -> usize {
        std::ptr::from_ref(self).addr()
    }

    #[inline(always)]
    fn alloc(&mut self, class: usize) -> *mut u8 {
        let span = self.open[class].head;
        if !span.is_null() {
            // SAFETY: spans in our lists are alive and ours; blocks on `free` are unused.
            unsafe {
                let block = (*span).free;
                if !block.is_null() {
                    (*span).free = (*block).next;
                    (*span).used += 1;
                    return block.cast();
                }
            }
        }
        self.alloc_slow(class)
    }

    /// Finds a block when none is waiting on the span in use.
    #[cold]
    #[inline(never)]
    fn alloc_slow(&mut self, class: usize) -> *mut u8 {
        let size = block_size(class);
        // SAFETY: spans in our lists are alive and ours, and one from the shared state becomes ours.
        unsafe {
            loop {
                while !self.open[class].head.is_null() {
                    let span = self.open[class].head;
                    if !(*span).free.is_null() || collect(span) {
                        let block = (*span).free;
                        (*span).free = (*block).next;
                        (*span).used += 1;
                        return block.cast();
                    }
                    let fresh = (*span).fresh as usize;
                    if fresh + size <= SPAN {
                        (*span).fresh = (fresh + size) as u32;
                        (*span).used += 1;
                        return span.cast::<u8>().add(fresh);
                    }
                    self.open[class].remove(span);
                    (*span).full = true;
                    self.full[class].push_back(span);
                }
                for _ in 0..LOOKED_AT {
                    let span = self.full[class].head;
                    if span.is_null() {
                        break;
                    }
                    self.full[class].remove(span);
                    if collect(span) {
                        (*span).full = false;
                        self.open[class].push_back(span);
                        break;
                    }
                    self.full[class].push_back(span);
                }
                if self.open[class].head.is_null() {
                    let span = shared().take(class);
                    if span.is_null() {
                        return null_mut();
                    }
                    (*span).owner.store(self.id(), Ordering::Relaxed);
                    (*span).full = false;
                    self.open[class].push_back(span);
                }
            }
        }
    }

    /// Gives up every span: empty ones to be used again, others until a heap needs their size.
    fn leave(&mut self) {
        for class in 0..CLASSES {
            for list in [&mut self.open[class], &mut self.full[class]] {
                while !list.head.is_null() {
                    let span = list.head;
                    // SAFETY: spans in our lists are alive and ours until the owner is cleared.
                    unsafe {
                        list.remove(span);
                        collect(span);
                        (*span).owner.store(0, Ordering::Relaxed);
                        let mut shared = shared();
                        if (*span).used == 0 {
                            let extra = shared.give(span);
                            drop(shared);
                            if !extra.is_null() {
                                pages::unmap(extra.cast());
                            }
                        } else {
                            (*span).next = shared.left[class];
                            shared.left[class] = span;
                        }
                    }
                }
            }
        }
    }

    /// SAFETY: `block` is an unused block of `span`, which this heap owns.
    #[inline(always)]
    unsafe fn free(&mut self, span: *mut Span, block: *mut Block) {
        unsafe {
            (*block).next = (*span).free;
            (*span).free = block;
            (*span).used -= 1;
            if (*span).used == 0 || (*span).full {
                self.free_slow(span);
            }
        }
    }

    /// SAFETY: this heap owns `span`.
    #[cold]
    unsafe fn free_slow(&mut self, span: *mut Span) {
        unsafe {
            let class = (*span).class as usize;
            if (*span).full {
                self.full[class].remove(span);
                (*span).full = false;
                self.open[class].push_back(span);
            }
            // The span in use stays, or one block taken and returned would map and unmap it.
            if (*span).used == 0 && self.open[class].head != span {
                self.open[class].remove(span);
                let extra = shared().give(span);
                if !extra.is_null() {
                    pages::unmap(extra.cast());
                }
            }
        }
    }
}

/// The allocator itself, for `#[global_allocator]`.
pub struct Allocator;

// SAFETY: a small block is a piece of a span of its class: at least as large as asked, at a
// multiple of 16, and handed out once until it is returned. Which side a block came from follows
// from its layout alone.
unsafe impl GlobalAlloc for Allocator {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if !is_small(layout) {
            // SAFETY: same contract as the caller's.
            return unsafe { System.alloc(layout) };
        }
        let class = class_of(layout.size());
        // SAFETY: the heap is this thread's, and nothing in it allocates while it is borrowed.
        HEAP.try_with(|heap| unsafe { (*heap.0.get()).alloc(class) })
            .unwrap_or_else(|_| LATE.lock().unwrap_or_else(PoisonError::into_inner).alloc(class))
    }

    #[inline]
    unsafe fn dealloc(&self, block: *mut u8, layout: Layout) {
        if !is_small(layout) {
            // SAFETY: same contract as the caller's.
            return unsafe { System.dealloc(block, layout) };
        }
        let span = span_of(block);
        let freed = HEAP.try_with(|heap| {
            let heap = heap.0.get();
            // SAFETY: the block is in use, so its span is alive. Only this thread makes itself owner.
            unsafe {
                let ours = (*span).owner.load(Ordering::Relaxed) == heap.addr();
                if ours {
                    (*heap).free(span, block.cast());
                }
                ours
            }
        });
        if freed != Ok(true) {
            // SAFETY: as above; the span is not ours.
            unsafe { free_remote(span, block.cast()) };
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if !is_small(layout) {
            // SAFETY: same contract as the caller's. The system often has zeroed memory at hand.
            return unsafe { System.alloc_zeroed(layout) };
        }
        // SAFETY: the block has room for the layout.
        unsafe {
            let block = self.alloc(layout);
            if !block.is_null() {
                block.write_bytes(0, layout.size());
            }
            block
        }
    }

    #[inline]
    unsafe fn realloc(&self, block: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: the caller promises a valid size for this alignment.
        let wanted = unsafe { Layout::from_size_align_unchecked(size, layout.align()) };
        match (is_small(layout), is_small(wanted)) {
            // SAFETY: same contract as the caller's.
            (false, false) => unsafe { System.realloc(block, layout, size) },
            (true, true) if class_of(layout.size()) == class_of(size) => block,
            // SAFETY: both blocks have room for the smaller size.
            _ => unsafe {
                let new = self.alloc(wanted);
                if !new.is_null() {
                    new.copy_from_nonoverlapping(block, layout.size().min(size));
                    self.dealloc(block, layout);
                }
                new
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 8).expect("layout")
    }

    fn take(size: usize) -> usize {
        // SAFETY: tests return blocks with the same layout; the whole block is written.
        unsafe {
            let block = Allocator.alloc(layout(size));
            assert!(!block.is_null() && block.addr().is_multiple_of(16));
            block.write_bytes((size % 251) as u8, size);
            block.expose_provenance()
        }
    }

    fn give(block: usize, size: usize) {
        let pointer = std::ptr::with_exposed_provenance_mut::<u8>(block);
        // SAFETY: the block came from `take` with this size.
        unsafe {
            assert!(std::slice::from_raw_parts(pointer, size).iter().all(|byte| *byte == (size % 251) as u8), "block {size} was overwritten");
            Allocator.dealloc(pointer, layout(size));
        }
    }

    #[test]
    fn every_size_fits_its_class() {
        for size in 1..=SMALL_MAX {
            let class = class_of(size);
            assert!(class < CLASSES && block_size(class) >= size && (class == 0 || block_size(class - 1) < size), "{size}");
        }
        assert_eq!(block_size(CLASSES - 1), SMALL_MAX);
    }

    #[test]
    fn blocks_keep_their_bytes_through_mixed_use() {
        let mut held = Vec::new();
        let mut seed = 7usize;
        for step in 0..200_000 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let random = seed >> 33;
            if held.len() < 5000 && !random.is_multiple_of(3) {
                let size = 1 + random % 1500;
                held.push((take(size), size));
            } else if !held.is_empty() {
                let (block, size) = held.swap_remove(random % held.len());
                give(block, size);
            }
            if step == 100_000 {
                held.drain(..).for_each(|(block, size)| give(block, size));
            }
        }
        held.into_iter().for_each(|(block, size)| give(block, size));
    }

    #[test]
    fn growing_moves_the_bytes_along() {
        // SAFETY: every size stays within the block's current layout.
        unsafe {
            let mut size = 1;
            let mut block = Allocator.alloc(layout(size));
            block.write(1);
            for next in [2, 16, 17, 300, 1024, 1025, 9000, 1000, 40] {
                block = Allocator.realloc(block, layout(size), next);
                size = next;
                assert_eq!(block.read(), 1);
            }
            Allocator.dealloc(block, layout(size));
            let zeroed = Allocator.alloc_zeroed(layout(200));
            assert!((0..200).all(|at| zeroed.add(at).read() == 0));
            Allocator.dealloc(zeroed, layout(200));
        }
    }

    #[test]
    fn blocks_go_between_threads_and_outlive_them() {
        for _ in 0..20 {
            let (send, receive) = std::sync::mpsc::channel::<(usize, usize)>();
            let makers: Vec<_> = (0..4)
                .map(|maker| {
                    let send = send.clone();
                    std::thread::spawn(move || {
                        for at in 0..5000 {
                            let size = 1 + (at * 37 + maker) % 1024;
                            send.send((take(size), size)).expect("receiver lives");
                        }
                    })
                })
                .collect();
            drop(send);
            let mut late = Vec::new();
            for (at, (block, size)) in receive.into_iter().enumerate() {
                if at % 2 == 0 { give(block, size) } else { late.push((block, size)) }
            }
            makers.into_iter().for_each(|maker| maker.join().expect("maker"));
            late.into_iter().for_each(|(block, size)| give(block, size));
        }
    }
}
