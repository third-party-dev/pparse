//! Minimal ABI v1 export set for the WASM profile check. The trait objects
//! force an indirect call, which is where the reference-types encoding of
//! prebuilt `core` and of default-target code shows up.
#![no_std]
use core::hint::black_box;
use core::panic::PanicInfo;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    loop {}
}

trait Op {
    fn run(&self, x: u32) -> u32;
}
struct Add(u32);
struct Mul(u32);
impl Op for Add {
    fn run(&self, x: u32) -> u32 { x.wrapping_add(self.0) }
}
impl Op for Mul {
    fn run(&self, x: u32) -> u32 { x.wrapping_mul(self.0) }
}
static OPS: [&(dyn Op + Sync); 2] = [&Add(3), &Mul(5)];

#[unsafe(no_mangle)] pub extern "C" fn pparse_abi_version() -> u32 { 1 }
#[unsafe(no_mangle)] pub extern "C" fn pparse_new() -> u32 { 1 }
#[unsafe(no_mangle)] pub extern "C" fn pparse_free(_: u32) {}
#[unsafe(no_mangle)] pub extern "C" fn pparse_alloc(context: u32, length: u32) -> u32 {
    black_box(OPS)[(context & 1) as usize].run(length) | 8
}
#[unsafe(no_mangle)] pub extern "C" fn pparse_step(_: u32, offset: u32, length: u32) -> u64 {
    (u64::from(offset) << 32) | u64::from(length)
}
#[unsafe(no_mangle)] pub extern "C" fn pparse_manifest(_: u32) -> u64 { 0 }
