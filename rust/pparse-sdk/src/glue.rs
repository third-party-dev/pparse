//! The only unsafe code in the SDK, in three small pieces:
//!
//! 1. [`Slots`]: the table that maps the 32-bit context handles of the ABI to contexts.
//!    A context is taken out of its slot while a call runs, so parallel steps on different
//!    contexts do not wait for each other and a context is never used twice at once.
//! 2. [`WasmAlloc`] (wasm32 only): the global allocator of a plugin module, a size-class
//!    free list over `memory.grow`. The module is single-threaded and imports nothing.
//! 3. The exported symbols, written by [`export_plugin!`](crate::export_plugin).
//!
//! No constructors run at load time and no global state is initialised before the first call.
#![allow(unsafe_code)]

use crate::context::{Context, Plugin};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, Ordering};

/// One handle's state. `Busy` means a call is running on the context, so the slot is
/// neither free nor available.
enum Slot<P: Plugin> {
    Free,
    Busy,
    Ready(Box<Context<P>>),
}

/// Context handles. A handle is the slot index plus one, so zero is never valid.
pub struct Slots<P: Plugin> {
    lock: AtomicBool,
    slots: UnsafeCell<Vec<Slot<P>>>,
}

// SAFETY: every access to `slots` happens while `lock` is held, and contexts are moved
// between threads only as whole boxes (callers promise a context is used by one thread at a time).
unsafe impl<P: Plugin> Sync for Slots<P> {}

impl<P: Plugin> Slots<P> {
    pub const fn new() -> Self {
        Self { lock: AtomicBool::new(false), slots: UnsafeCell::new(Vec::new()) }
    }

    fn locked<R>(&self, f: impl FnOnce(&mut Vec<Slot<P>>) -> R) -> R {
        while self.lock.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        // SAFETY: the lock gives exclusive access until the release below.
        let r = f(unsafe { &mut *self.slots.get() });
        self.lock.store(false, Ordering::Release);
        r
    }

    /// A new context.
    pub fn create(&self) -> u32 {
        let ctx = Box::new(Context::<P>::new());
        self.locked(|v| {
            let i = match v.iter().position(|s| matches!(s, Slot::Free)) {
                Some(i) => i,
                None => {
                    v.push(Slot::Free);
                    v.len() - 1
                }
            };
            v[i] = Slot::Ready(ctx);
            i as u32 + 1
        })
    }

    /// Like `create`, but fails (0) while a context is live: a wasm instance holds one context.
    pub fn create_single(&self) -> u32 {
        if self.locked(|v| v.iter().any(|s| !matches!(s, Slot::Free))) { 0 } else { self.create() }
    }

    /// Release a context that is not mid-call. Unknown or busy handles are ignored.
    pub fn free(&self, handle: u32) {
        let old = self.locked(|v| match v.get_mut((handle as usize).wrapping_sub(1)) {
            Some(s @ Slot::Ready(_)) => core::mem::replace(s, Slot::Free),
            _ => Slot::Free,
        });
        drop(old);
    }

    /// Run `f` on the context. `None` for an unknown handle or a context already in use.
    pub fn with<R>(&self, handle: u32, f: impl FnOnce(&mut Context<P>) -> R) -> Option<R> {
        let idx = (handle as usize).wrapping_sub(1);
        let mut ctx = self.locked(|v| match v.get_mut(idx) {
            Some(s @ Slot::Ready(_)) => match core::mem::replace(s, Slot::Busy) {
                Slot::Ready(c) => Some(c),
                _ => None,
            },
            _ => None,
        })?;
        let r = f(&mut ctx);
        self.locked(|v| v[idx] = Slot::Ready(ctx));
        Some(r)
    }
}

impl<P: Plugin> Default for Slots<P> {
    fn default() -> Self {
        Self::new()
    }
}

/// The function table returned by the native entry symbol (`struct pparse_plugin_v1`).
#[repr(C)]
pub struct TableV1 {
    pub abi_version: u32,
    pub new_context: extern "C" fn() -> u32,
    pub free_context: extern "C" fn(u32),
    pub alloc: extern "C" fn(u32, u32) -> u32,
    pub step: extern "C" fn(u32, u32, u32) -> u64,
    pub manifest: extern "C" fn(u32) -> u64,
    pub arena_base: extern "C" fn(u32) -> *mut u8,
}

// SAFETY: a table is immutable data: integers and function pointers.
unsafe impl Sync for TableV1 {}

/// Turn a packed (offset, length) into a packed (address, length) for wasm, where offsets
/// index linear memory.
pub fn rebase(packed: u64, base: usize) -> u64 {
    if packed == 0 {
        return 0;
    }
    let off = (packed >> 32) as usize + base;
    (off as u64) << 32 | (packed & 0xffff_ffff)
}

#[cfg(target_arch = "wasm32")]
mod wasm_alloc {
    use core::alloc::{GlobalAlloc, Layout};
    use core::cell::UnsafeCell;

    const PAGE: usize = 65536;
    const BINS: usize = 33;

    struct State {
        bins: [*mut u8; BINS],
        cur: usize,
        end: usize,
    }

    /// Size-class free list: blocks are powers of two and are never coalesced.
    pub struct WasmAlloc(UnsafeCell<State>);

    // SAFETY: wasm plugin modules are single-threaded (no atomics in the profile).
    unsafe impl Sync for WasmAlloc {}

    impl WasmAlloc {
        pub const fn new() -> Self {
            Self(UnsafeCell::new(State { bins: [core::ptr::null_mut(); BINS], cur: 0, end: 0 }))
        }
    }

    unsafe impl GlobalAlloc for WasmAlloc {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            let st = unsafe { &mut *self.0.get() };
            let size = layout.size().max(layout.align()).max(16).next_power_of_two();
            let bin = size.trailing_zeros() as usize;
            let head = st.bins[bin];
            if !head.is_null() {
                // The first word of a free block links to the next free block.
                st.bins[bin] = unsafe { *(head as *mut *mut u8) };
                return head;
            }
            let mut start = (st.cur + layout.align() - 1) & !(layout.align() - 1);
            if start + size > st.end || st.cur == 0 {
                let need = size + layout.align();
                let pages = need.div_ceil(PAGE);
                #[allow(unused_unsafe)]
                let old = unsafe { core::arch::wasm32::memory_grow::<0>(pages) };
                if old == usize::MAX {
                    return core::ptr::null_mut();
                }
                start = old * PAGE;
                start = (start + layout.align() - 1) & !(layout.align() - 1);
                st.end = (old + pages) * PAGE;
                if start == 0 {
                    // Address zero is reserved for null.
                    start = layout.align().max(16);
                }
            }
            st.cur = start + size;
            start as *mut u8
        }

        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            let st = unsafe { &mut *self.0.get() };
            let size = layout.size().max(layout.align()).max(16).next_power_of_two();
            let bin = size.trailing_zeros() as usize;
            unsafe { *(ptr as *mut *mut u8) = st.bins[bin] };
            st.bins[bin] = ptr;
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub use wasm_alloc::WasmAlloc;

/// Export a plugin.
///
/// `export_plugin!(pparse_plugin_v1_<id>, MyPlugin)` writes, for native targets, the entry
/// symbol returning the function table; for wasm32, the `pparse_*` exports, the global
/// allocator and a panic handler. The symbol name must be `pparse_plugin_v1_` followed by the
/// manifest id (the host checks that they match).
#[macro_export]
macro_rules! export_plugin {
    ($symbol:ident, $plugin:ty) => {
        #[allow(unsafe_code)]
        const _: () = {
            static SLOTS: $crate::glue::Slots<$plugin> = $crate::glue::Slots::new();

                #[cfg(not(target_arch = "wasm32"))]
                extern "C" fn n_new_context() -> u32 {
                    SLOTS.create()
                }
                #[cfg(not(target_arch = "wasm32"))]
                extern "C" fn n_free_context(h: u32) {
                    SLOTS.free(h)
                }
                #[cfg(not(target_arch = "wasm32"))]
                extern "C" fn n_alloc(h: u32, len: u32) -> u32 {
                    SLOTS.with(h, |c| c.alloc(len)).unwrap_or(0)
                }
                #[cfg(not(target_arch = "wasm32"))]
                extern "C" fn n_step(h: u32, off: u32, len: u32) -> u64 {
                    SLOTS.with(h, |c| c.step(off, len)).unwrap_or(0)
                }
                #[cfg(not(target_arch = "wasm32"))]
                extern "C" fn n_manifest(h: u32) -> u64 {
                    SLOTS.with(h, |c| c.manifest()).unwrap_or(0)
                }
                #[cfg(not(target_arch = "wasm32"))]
                extern "C" fn n_arena_base(h: u32) -> *mut u8 {
                    SLOTS.with(h, |c| c.arena().base_addr() as *mut u8).unwrap_or(core::ptr::null_mut())
                }

            #[cfg(not(target_arch = "wasm32"))]
            static TABLE: $crate::glue::TableV1 = $crate::glue::TableV1 {
                abi_version: 1,
                new_context: n_new_context,
                free_context: n_free_context,
                alloc: n_alloc,
                step: n_step,
                manifest: n_manifest,
                arena_base: n_arena_base,
            };

            #[cfg(not(target_arch = "wasm32"))]
            #[unsafe(no_mangle)]
            pub extern "C" fn $symbol() -> *const $crate::glue::TableV1 {
                &TABLE
            }

            // For static linking (plan 8.8): a pointer to the entry in the section `pparse_plugins`, which a host built with the
            // `static-plugins` feature of pparse-platform walks between `__start_pparse_plugins` and `__stop_pparse_plugins`.
            // In a shared library nobody reads it.
            #[cfg(all(target_os = "linux", not(target_arch = "wasm32")))]
            #[used]
            #[unsafe(link_section = "pparse_plugins")]
            static PPARSE_STATIC_ENTRY: extern "C" fn() -> *const $crate::glue::TableV1 = $symbol;

            $crate::bare_runtime!();

            #[cfg(target_arch = "wasm32")]
            #[global_allocator]
            static ALLOC: $crate::glue::WasmAlloc = $crate::glue::WasmAlloc::new();

            #[cfg(target_arch = "wasm32")]
            #[panic_handler]
            fn panic(_: &core::panic::PanicInfo) -> ! {
                core::arch::wasm32::unreachable()
            }

            // A wasm instance holds exactly one live context.
            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn pparse_abi_version() -> u32 {
                1
            }
            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn pparse_new() -> u32 {
                SLOTS.create_single()
            }
            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn pparse_free(h: u32) {
                SLOTS.free(h)
            }
            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn pparse_alloc(h: u32, len: u32) -> u32 {
                SLOTS
                    .with(h, |c| match c.alloc(len) {
                        0 => 0,
                        off => (c.arena().base_addr() + off as usize) as u32,
                    })
                    .unwrap_or(0)
            }
            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn pparse_step(h: u32, addr: u32, len: u32) -> u64 {
                SLOTS
                    .with(h, |c| {
                        let off = (addr as usize).wrapping_sub(c.arena().base_addr()) as u32;
                        let packed = c.step(off, len);
                        $crate::glue::rebase(packed, c.arena().base_addr())
                    })
                    .unwrap_or(0)
            }
            #[cfg(target_arch = "wasm32")]
            #[unsafe(no_mangle)]
            pub extern "C" fn pparse_manifest(h: u32) -> u64 {
                SLOTS
                    .with(h, |c| {
                        let packed = c.manifest();
                        $crate::glue::rebase(packed, c.arena().base_addr())
                    })
                    .unwrap_or(0)
            }
        };
    };
}

/// The allocator and the panic handler of a native plugin without the standard library ([`crate::bare`]).
#[cfg(pparse_bare)]
#[doc(hidden)]
#[macro_export]
macro_rules! bare_runtime {
    () => {
        #[global_allocator]
        static BARE_ALLOC: $crate::bare::Alloc = $crate::bare::Alloc::new();

        #[panic_handler]
        fn bare_panic(info: &core::panic::PanicInfo) -> ! {
            $crate::bare::panic(info)
        }
    };
}

/// Otherwise the standard library has them, or a module its own.
#[cfg(not(pparse_bare))]
#[doc(hidden)]
#[macro_export]
macro_rules! bare_runtime {
    () => {};
}
