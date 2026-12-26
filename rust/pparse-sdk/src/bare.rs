//! What a native plugin has in place of the standard library (`--cfg pparse_bare`): memory and a panic handler.
//!
//! Two ways to build one (packages/pparse/buildconfig):
//!
//! - **as a library that needs no other one** (`--cfg pparse_bare --cfg pparse_alone`): memory straight from the system, and the
//!   few functions that the compiler calls by itself. Such a library loads into any host, also into a static one on a system
//!   without a libc, or with another one.
//! - **linked into the host** (`--cfg pparse_bare`): both come from the host's libc.
//!
//! A panic ends the host in either case, as it does with the standard library: native plugins are trusted (spec/abi-v1.md).

#![allow(unsafe_code)]

#[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
compile_error!("plugins without libc are only there for Linux on x86-64");

use core::fmt::Write;

#[cfg(pparse_alone)]
pub use alone::Alloc;
#[cfg(not(pparse_alone))]
pub use linked::Alloc;
#[cfg(pparse_alone)]
use alone::{abort, write};
#[cfg(not(pparse_alone))]
use linked::{abort, write};

struct Stderr;

impl Write for Stderr {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        write(s.as_bytes());
        Ok(())
    }
}

/// Say where, and end the process.
pub fn panic(info: &core::panic::PanicInfo) -> ! {
    let _ = writeln!(Stderr, "a plugin panicked: {info}");
    abort()
}

#[cfg(not(pparse_alone))]
mod linked {
    use core::alloc::{GlobalAlloc, Layout};
    use core::ffi::c_void;

    unsafe extern "C" {
        fn malloc(size: usize) -> *mut c_void;
        fn calloc(n: usize, size: usize) -> *mut c_void;
        fn realloc(p: *mut c_void, size: usize) -> *mut c_void;
        fn aligned_alloc(align: usize, size: usize) -> *mut c_void;
        fn free(p: *mut c_void);
        #[link_name = "abort"]
        fn c_abort() -> !;
        #[link_name = "write"]
        fn c_write(fd: i32, data: *const u8, len: usize) -> isize;
    }

    pub fn abort() -> ! {
        // SAFETY: abort has no preconditions.
        unsafe { c_abort() }
    }

    pub fn write(data: &[u8]) {
        // SAFETY: the pointer and the length are those of a slice.
        unsafe { c_write(2, data.as_ptr(), data.len()) };
    }

    /// The host's `malloc`.
    pub struct Alloc;

    impl Alloc {
        pub const fn new() -> Self {
            Alloc
        }
    }

    impl Default for Alloc {
        fn default() -> Self {
            Self::new()
        }
    }

    /// What `malloc` aligns to on this target.
    const ALIGN: usize = 16;

    // SAFETY: the functions of libc keep the contract of `GlobalAlloc`; larger alignments go to `aligned_alloc`.
    unsafe impl GlobalAlloc for Alloc {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            unsafe { if l.align() <= ALIGN { malloc(l.size()) } else { aligned_alloc(l.align(), l.size().next_multiple_of(l.align())) } }.cast()
        }

        unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
            if l.align() <= ALIGN {
                return unsafe { calloc(1, l.size()) }.cast();
            }
            let p = unsafe { self.alloc(l) };
            if !p.is_null() {
                unsafe { p.write_bytes(0, l.size()) };
            }
            p
        }

        unsafe fn dealloc(&self, p: *mut u8, _: Layout) {
            unsafe { free(p.cast()) }
        }

        unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
            if l.align() <= ALIGN {
                return unsafe { realloc(p.cast(), size) }.cast();
            }
            let new = unsafe { self.alloc(Layout::from_size_align_unchecked(size, l.align())) };
            if !new.is_null() {
                unsafe {
                    new.copy_from_nonoverlapping(p, l.size().min(size));
                    free(p.cast());
                }
            }
            new
        }
    }
}

#[cfg(pparse_alone)]
mod alone {
    use core::alloc::{GlobalAlloc, Layout};
    use core::arch::asm;
    use core::cell::UnsafeCell;
    use core::ptr::null_mut;
    use core::sync::atomic::{AtomicBool, Ordering};

    const WRITE: usize = 1;
    const MMAP: usize = 9;
    const MUNMAP: usize = 11;
    const MREMAP: usize = 25;
    const GETPID: usize = 39;
    const GETTID: usize = 186;
    const TGKILL: usize = 234;
    const EXIT_GROUP: usize = 231;
    const SIGABRT: usize = 6;

    /// A system call; what it needs is the concern of the caller.
    unsafe fn call(n: usize, a: [usize; 6]) -> usize {
        let r;
        unsafe {
            asm!("syscall", inlateout("rax") n => r, in("rdi") a[0], in("rsi") a[1], in("rdx") a[2], in("r10") a[3], in("r8") a[4], in("r9") a[5],
                 lateout("rcx") _, lateout("r11") _, options(nostack))
        };
        r
    }

    pub fn abort() -> ! {
        // SAFETY: these calls touch no memory. The signal is that of libc's abort; if it is blocked or handled, the process ends all the same.
        unsafe {
            let (process, thread) = (call(GETPID, [0; 6]), call(GETTID, [0; 6]));
            call(TGKILL, [process, thread, SIGABRT, 0, 0, 0]);
            loop {
                call(EXIT_GROUP, [134, 0, 0, 0, 0, 0]);
            }
        }
    }

    pub fn write(data: &[u8]) {
        // SAFETY: the kernel reads the slice.
        unsafe { call(WRITE, [2, data.as_ptr() as usize, data.len(), 0, 0, 0]) };
    }

    const PAGE: usize = 4096;
    /// From this size on, a block has pages of its own: they go back to the system, and grow without being copied.
    const LARGE: usize = 128 << 10;
    /// What is taken from the system for smaller ones, at once.
    const CHUNK: usize = 1 << 20;
    /// Classes of sizes: 16, then four to each doubling, so that at most a fifth of a block is wasted.
    const CLASSES: usize = 56;
    /// So many threads can be in the allocator without waiting for each other, if they fall into different shards.
    const SHARDS: usize = 8;

    fn pages(size: usize) -> *mut u8 {
        // SAFETY: new private memory (PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS).
        address(unsafe { call(MMAP, [0, size, 3, 0x22, usize::MAX, 0]) })
    }

    /// The address a call gave; null if it is an error (-4095 to -1).
    fn address(r: usize) -> *mut u8 {
        if r > usize::MAX - 4096 { null_mut() } else { r as *mut u8 }
    }

    /// The class of a size, and how large its blocks are.
    fn class(size: usize) -> (usize, usize) {
        if size <= 64 {
            let n = size.div_ceil(16).max(1);
            return (n - 1, n * 16);
        }
        // 80, 96, 112, 128, 160, ...
        let top = usize::BITS as usize - 1 - (size - 1).leading_zeros() as usize;
        let step = 1usize << (top - 2);
        let n = (size - (1 << top)).div_ceil(step);
        (4 + (top - 6) * 4 + n - 1, (1 << top) + n * step)
    }

    struct Shard {
        busy: AtomicBool,
        state: UnsafeCell<State>,
    }

    struct State {
        free: [*mut u8; CLASSES],
        at: usize,
        end: usize,
    }

    /// Lists of free blocks by size. A block goes to the list of the thread that frees it, whoever took it.
    pub struct Alloc([Shard; SHARDS]);

    // SAFETY: the state of a shard is only used while `busy` is held.
    unsafe impl Sync for Alloc {}

    impl Alloc {
        pub const fn new() -> Self {
            Alloc([const { Shard { busy: AtomicBool::new(false), state: UnsafeCell::new(State { free: [null_mut(); CLASSES], at: 0, end: 0 }) } }; SHARDS])
        }

        fn with<R>(&self, f: impl FnOnce(&mut State) -> R) -> R {
            // Threads differ in where their stacks are.
            let here = 0u8;
            let shard = &self.0[(&raw const here as usize >> 20).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> (usize::BITS - SHARDS.trailing_zeros())];
            while shard.busy.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
                core::hint::spin_loop();
            }
            // SAFETY: the lock gives exclusive access until the release below; `f` does not allocate.
            let r = f(unsafe { &mut *shard.state.get() });
            shard.busy.store(false, Ordering::Release);
            r
        }
    }

    impl Default for Alloc {
        fn default() -> Self {
            Self::new()
        }
    }

    fn large(size: usize) -> usize {
        size.next_multiple_of(PAGE)
    }

    /// The size that decides: blocks of a class are only aligned to 16, so a larger alignment takes pages.
    fn is_large(l: Layout) -> bool {
        l.size() >= LARGE || l.align() > 16
    }

    // SAFETY: a block is in use once: it leaves its list or its chunk under the lock, or is a mapping of its own.
    unsafe impl GlobalAlloc for Alloc {
        unsafe fn alloc(&self, l: Layout) -> *mut u8 {
            if l.align() > PAGE || l.size() > isize::MAX as usize - PAGE {
                return null_mut();
            }
            if is_large(l) {
                return pages(large(l.size().max(1)));
            }
            let (n, size) = class(l.size());
            self.with(|s| {
                let head = s.free[n];
                if !head.is_null() {
                    // SAFETY: the first word of a free block is the next one of its list.
                    s.free[n] = unsafe { *head.cast::<*mut u8>() };
                    return head;
                }
                if s.end - s.at < size {
                    let chunk = pages(CHUNK) as usize;
                    if chunk == 0 {
                        return null_mut();
                    }
                    (s.at, s.end) = (chunk, chunk + CHUNK);
                }
                s.at += size;
                (s.at - size) as *mut u8
            })
        }

        unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
            let p = unsafe { self.alloc(l) };
            if !p.is_null() && !is_large(l) {
                unsafe { p.write_bytes(0, l.size()) }; // new pages are zero already
            }
            p
        }

        unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
            if is_large(l) {
                unsafe { call(MUNMAP, [p as usize, large(l.size().max(1)), 0, 0, 0, 0]) };
                return;
            }
            let (n, _) = class(l.size());
            self.with(|s| {
                unsafe { *p.cast::<*mut u8>() = s.free[n] };
                s.free[n] = p;
            })
        }

        unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
            let new = unsafe { Layout::from_size_align_unchecked(size, l.align()) };
            if size > isize::MAX as usize - PAGE {
                return null_mut();
            }
            match (is_large(l), is_large(new)) {
                // MREMAP_MAYMOVE
                (true, true) => return address(unsafe { call(MREMAP, [p as usize, large(l.size().max(1)), large(size.max(1)), 1, 0, 0]) }),
                (false, false) if class(l.size()) == class(size) => return p,
                _ => {}
            }
            unsafe {
                let to = self.alloc(new);
                if !to.is_null() {
                    to.copy_from_nonoverlapping(p, l.size().min(size));
                    self.dealloc(p, l);
                }
                to
            }
        }
    }

    /// These two are named in what `core` was built with; nothing unwinds here (`panic = "abort"`).
    #[cfg(not(test))]
    #[unsafe(no_mangle)]
    extern "C" fn rust_eh_personality() {}

    #[cfg(not(test))]
    #[unsafe(no_mangle)]
    extern "C" fn _Unwind_Resume() -> ! {
        abort()
    }

    // What the compiler calls by itself, and libc would have. The string instructions of the processor do the long ones; they are in
    // `asm!`, so that the compiler does not make a call of the same function out of them.

    unsafe fn load<T>(p: *const u8) -> T {
        unsafe { p.cast::<T>().read_unaligned() }
    }

    unsafe fn store<T>(p: *mut u8, v: T) {
        unsafe { p.cast::<T>().write_unaligned(v) }
    }

    type V = core::arch::x86_64::__m128i;

    /// Up to 64 bytes: read all of them before anything is written, so that the places may overlap.
    #[inline(always)]
    unsafe fn copy_short(d: *mut u8, s: *const u8, n: usize) {
        unsafe {
            match n {
                0 => {}
                1..=3 => {
                    let (a, b, c) = (*s, *s.add(n / 2), *s.add(n - 1));
                    *d = a;
                    *d.add(n / 2) = b;
                    *d.add(n - 1) = c;
                }
                4..=7 => {
                    let (a, b): (u32, u32) = (load(s), load(s.add(n - 4)));
                    store(d, a);
                    store(d.add(n - 4), b);
                }
                8..=15 => {
                    let (a, b): (u64, u64) = (load(s), load(s.add(n - 8)));
                    store(d, a);
                    store(d.add(n - 8), b);
                }
                16..=32 => {
                    let (a, b): (V, V) = (load(s), load(s.add(n - 16)));
                    store(d, a);
                    store(d.add(n - 16), b);
                }
                _ => {
                    let (a, b, c, e): (V, V, V, V) = (load(s), load(s.add(16)), load(s.add(n - 32)), load(s.add(n - 16)));
                    store(d, a);
                    store(d.add(16), b);
                    store(d.add(n - 32), c);
                    store(d.add(n - 16), e);
                }
            }
        }
    }

    /// Blocks of 16 bytes up to here, the string instruction from here on: it takes some time to start.
    const STRING: usize = 1024;

    #[unsafe(no_mangle)]
    unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
        unsafe {
            if n <= 64 {
                copy_short(d, s, n);
            } else if n < STRING {
                let last: V = load(s.add(n - 16));
                let mut i = 0;
                while i + 16 < n {
                    store::<V>(d.add(i), load(s.add(i)));
                    i += 16;
                }
                store(d.add(n - 16), last);
            } else {
                asm!("rep movsb", inout("rcx") n => _, inout("rdi") d => _, inout("rsi") s => _, options(nostack, preserves_flags));
            }
        }
        d
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
        unsafe {
            if n <= 64 {
                copy_short(d, s, n);
            } else if (d as usize).wrapping_sub(s as usize) >= n {
                // Forwards is right: the target is not inside what is still to be read.
                if (s as usize).wrapping_sub(d as usize) >= n {
                    return memcpy(d, s, n);
                }
                let last: V = load(s.add(n - 16));
                let mut i = 0;
                while i + 16 < n {
                    store::<V>(d.add(i), load(s.add(i)));
                    i += 16;
                }
                store(d.add(n - 16), last);
            } else {
                let first: V = load(s);
                let mut i = n;
                while i > 16 {
                    i -= 16;
                    store::<V>(d.add(i), load(s.add(i)));
                }
                store(d, first);
            }
        }
        d
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn memset(d: *mut u8, c: i32, n: usize) -> *mut u8 {
        unsafe {
            if n < 16 {
                let mut i = 0;
                while i < n {
                    d.add(i).write_volatile(c as u8);
                    i += 1;
                }
            } else if n < STRING {
                let v: V = core::arch::x86_64::_mm_set1_epi8(c as i8);
                let mut i = 0;
                while i + 16 < n {
                    store(d.add(i), v);
                    i += 16;
                }
                store(d.add(n - 16), v);
            } else {
                asm!("rep stosb", inout("rcx") n => _, inout("rdi") d => _, in("al") c as u8, options(nostack, preserves_flags));
            }
        }
        d
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        unsafe {
            let mut i = 0;
            while i + 8 <= n {
                let (x, y): (u64, u64) = (load(a.add(i)), load(b.add(i)));
                if x != y {
                    return if x.swap_bytes() < y.swap_bytes() { -1 } else { 1 };
                }
                i += 8;
            }
            while i < n {
                let (x, y) = (a.add(i).read_volatile(), b.add(i).read_volatile());
                if x != y {
                    return i32::from(x) - i32::from(y);
                }
                i += 1;
            }
        }
        0
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
        unsafe { memcmp(a, b, n) }
    }

    #[unsafe(no_mangle)]
    unsafe extern "C" fn strlen(s: *const u8) -> usize {
        let mut n = 0;
        while unsafe { s.add(n).read_volatile() } != 0 {
            n += 1;
        }
        n
    }
}

/// `RUSTFLAGS="--cfg pparse_bare --cfg pparse_alone" cargo test -p pparse-sdk bare` (tools/test.sh): the test program itself then
/// uses these functions, too.
#[cfg(all(test, pparse_alone))]
mod tests {
    use super::Alloc;
    use core::alloc::{GlobalAlloc, Layout};
    use std::vec::Vec;
    use std::{thread, vec};

    unsafe extern "C" {
        fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8;
        fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8;
        fn memset(d: *mut u8, c: i32, n: usize) -> *mut u8;
        fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32;
    }

    fn lengths() -> impl Iterator<Item = usize> {
        (0..200).chain([255, 256, 257, 1000, 1023, 1024, 1025, 4096, 5000])
    }

    fn some(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    #[test]
    fn bytes_are_copied_filled_and_compared() {
        for n in lengths() {
            for at in [0, 1, 7] {
                let from = some(n + at);
                let mut to = vec![0xee; n + at + 2];
                unsafe { memcpy(to.as_mut_ptr().add(at + 1), from.as_ptr().add(at), n) };
                assert!((0..at + 1).all(|i| to[i] == 0xee) && to[n + at + 1] == 0xee, "{n}");
                assert!((0..n).all(|i| to[at + 1 + i] == from[at + i]), "{n}");
                unsafe { memset(to.as_mut_ptr().add(at), 0x1a5, n) };
                assert!((0..n).all(|i| to[at + i] == 0xa5), "{n}");
                assert!(n + at + 1 == to.len() - 1 && to[to.len() - 1] == 0xee && (0..at).all(|i| to[i] == 0xee), "{n}");
            }
            let a = some(n);
            assert_eq!(unsafe { memcmp(a.as_ptr(), a.clone().as_ptr(), n) }, 0);
            for i in [0, n / 2, n.saturating_sub(1)].into_iter().filter(|i| *i < n) {
                let mut b = a.clone();
                b[i] ^= 0x80;
                let sign = unsafe { memcmp(a.as_ptr(), b.as_ptr(), n) };
                assert_eq!(sign > 0, a[i] > b[i], "{n} at {i}");
                assert_ne!(sign, 0);
            }
        }
    }

    #[test]
    fn overlapping_places_are_moved_in_both_directions() {
        for n in lengths() {
            for by in [1, 3, 8, 15, 16, 17, 40, 200] {
                let all = some(n + by);
                let mut up = all.clone();
                unsafe { memmove(up.as_mut_ptr().add(by), up.as_ptr(), n) };
                assert!((0..n).all(|i| up[by + i] == all[i]) && (0..by.min(n)).all(|i| up[i] == all[i]), "{n} up {by}");
                let mut down = all.clone();
                unsafe { memmove(down.as_mut_ptr(), down.as_ptr().add(by), n) };
                assert!((0..n).all(|i| down[i] == all[by + i]), "{n} down {by}");
            }
        }
    }

    #[test]
    fn blocks_of_several_threads_do_not_touch_each_other() {
        static ALLOC: Alloc = Alloc::new();
        // Its own block for each: (address, layout, the byte it is filled with).
        let work = |seed: usize| {
            let mut kept: Vec<(usize, Layout, u8)> = Vec::new();
            let mut x = seed as u64 * 0x9e37_79b9 + 1;
            for round in 0..20_000usize {
                x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let r = (x >> 33) as usize;
                let size = match r % 100 {
                    0 => 100_000 + r % 200_000,
                    1..=10 => r % 5000,
                    _ => r % 200,
                };
                let l = Layout::from_size_align(size.max(1), 1 << (r % 5)).unwrap();
                unsafe {
                    if round % 3 == 0 && !kept.is_empty() {
                        let i = r % kept.len();
                        let (p, old, fill) = kept[i];
                        let p = ALLOC.realloc(p as *mut u8, old, l.size());
                        let new = Layout::from_size_align(l.size(), old.align()).unwrap();
                        assert!((0..old.size().min(l.size())).all(|i| *p.add(i) == fill));
                        p.write_bytes(fill, new.size());
                        kept[i] = (p as usize, new, fill);
                    } else if kept.len() > 200 {
                        let (p, l, fill) = kept.swap_remove(r % kept.len());
                        assert!((0..l.size()).all(|i| *(p as *const u8).add(i) == fill));
                        ALLOC.dealloc(p as *mut u8, l);
                    } else {
                        let p = ALLOC.alloc_zeroed(l);
                        assert!(!p.is_null() && p as usize % l.align() == 0);
                        assert!((0..l.size()).all(|i| *p.add(i) == 0));
                        p.write_bytes(r as u8, l.size());
                        kept.push((p as usize, l, r as u8));
                    }
                }
            }
        };
        thread::scope(|s| (0..8).for_each(|i| drop(s.spawn(move || work(i)))));
        for l in [Layout::from_size_align(100, 4096).unwrap(), Layout::from_size_align(1, 64).unwrap()] {
            assert_eq!(unsafe { ALLOC.alloc(l) } as usize % l.align(), 0);
        }
        assert!(unsafe { ALLOC.alloc(Layout::from_size_align(isize::MAX as usize - 7, 8).unwrap()) }.is_null());
    }
}
