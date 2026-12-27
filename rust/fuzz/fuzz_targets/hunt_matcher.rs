//! Any tags in any bytes: the matcher gives the same hits as a simple search, however they are asked for.
#![no_main]
use libfuzzer_sys::fuzz_target;

#[path = "../../pparse-hunt/tests/common/random.rs"]
mod random;

fuzz_target!(|data: &[u8]| {
    let mut r = random::Random(0x9e3779b97f4a7c15, data);
    let length = 1 + r.to(2000);
    random::compare(&mut r, length);
});
