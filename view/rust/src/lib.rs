//! The session of one parse: what the views of pparse-view talk to. PROTOCOL.md says how.
#![forbid(unsafe_code)]

pub mod cli;
pub mod engine;
pub mod export;
pub mod explorer;
pub mod fields;
pub mod frames;
pub mod notes;
pub mod overview;
pub mod places;
pub mod rows;
pub mod search;
pub mod server;
pub mod session;
#[cfg(unix)]
pub mod share;
#[cfg(unix)]
pub mod tui;
pub mod value;

pub fn base64(b: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = u32::from(c[0]) << 16 | u32::from(*c.get(1).unwrap_or(&0)) << 8 | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { ABC[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}
