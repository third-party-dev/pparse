//! Names a parser has seen, as hashes: finding duplicates without keeping the names.

/// Two independent 64-bit hashes of a name. Not made to withstand names chosen to collide.
pub fn hash(name: &[u8]) -> (u64, u64) {
    let (mut a, mut b) = (0xcbf29ce484222325u64, 0x84222325cbf29ce4u64);
    for &c in name {
        a = (a ^ c as u64).wrapping_mul(0x100000001b3);
        b = (b.rotate_left(5) ^ c as u64).wrapping_mul(0x9e3779b97f4a7c15);
    }
    (a, b)
}
