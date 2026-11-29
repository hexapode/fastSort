use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

/// Global allocator wrapper that enforces zero heap allocations during `fast_sort` calls.
pub struct GuardedAllocator;

static GUARD_ACTIVE: AtomicBool = AtomicBool::new(false);
static VIOLATIONS: AtomicUsize = AtomicUsize::new(0);

#[global_allocator]
static ALLOCATOR: GuardedAllocator = GuardedAllocator;

unsafe impl GlobalAlloc for GuardedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if GUARD_ACTIVE.load(Ordering::Relaxed) {
            VIOLATIONS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if GUARD_ACTIVE.load(Ordering::Relaxed) {
            VIOLATIONS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Runs `f` while monitoring for any heap allocations. Returns the number of allocation violations.
pub fn run_zero_alloc<F: FnOnce()>(f: F) -> usize {
    VIOLATIONS.store(0, Ordering::SeqCst);
    GUARD_ACTIVE.store(true, Ordering::SeqCst);
    f();
    GUARD_ACTIVE.store(false, Ordering::SeqCst);
    VIOLATIONS.load(Ordering::SeqCst)
}
