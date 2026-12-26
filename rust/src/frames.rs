//! Frames: a length (u32, little-endian) that counts what follows it, a kind, and the body. Kind 1 is JSON. Kind 2 is JSON with bytes:
//! the length of the JSON (u32, little-endian), the JSON, the bytes.

use serde_json::Value as Json;
use std::io::{self, Read, Write};

pub const JSON: u8 = 1;
pub const BYTES: u8 = 2;
/// The longest frame that is read. What a view sends is small.
pub const MAX: u32 = 16 << 20;

pub fn json(v: &Json) -> Vec<u8> {
    let body = v.to_string().into_bytes();
    let mut out = Vec::with_capacity(body.len() + 5);
    out.extend_from_slice(&(body.len() as u32 + 1).to_le_bytes());
    out.push(JSON);
    out.extend_from_slice(&body);
    out
}

pub fn bytes(v: &Json, data: &[u8]) -> Vec<u8> {
    let head = v.to_string().into_bytes();
    let mut out = Vec::with_capacity(head.len() + data.len() + 9);
    out.extend_from_slice(&((head.len() + data.len()) as u32 + 5).to_le_bytes());
    out.push(BYTES);
    out.extend_from_slice(&(head.len() as u32).to_le_bytes());
    out.extend_from_slice(&head);
    out.extend_from_slice(data);
    out
}

/// The next frame: its kind and body. `None` at the end of the stream, if that is between two frames.
pub fn read(r: &mut impl Read) -> io::Result<Option<(u8, Vec<u8>)>> {
    let mut len = [0u8; 4];
    let mut got = 0;
    while got < 4 {
        match r.read(&mut len[got..])? {
            0 if got == 0 => return Ok(None),
            0 => return Err(io::ErrorKind::UnexpectedEof.into()),
            n => got += n,
        }
    }
    let len = u32::from_le_bytes(len);
    if len == 0 || len > MAX {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("a frame of {len} bytes")));
    }
    // Memory follows what comes, not what the length claims.
    let mut body = Vec::new();
    r.take(len.into()).read_to_end(&mut body)?;
    if body.len() != len as usize {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    let kind = body.remove(0);
    Ok(Some((kind, body)))
}

/// The JSON and the bytes of a frame, of either kind.
pub fn open(kind: u8, body: &[u8]) -> Option<(Json, &[u8])> {
    let (head, data) = match kind {
        JSON => (body, &[][..]),
        BYTES => {
            let n = u32::from_le_bytes(body.get(..4)?.try_into().ok()?) as usize;
            (body.get(4..4usize.checked_add(n)?)?, &body[4 + n..])
        }
        _ => return None,
    };
    Some((serde_json::from_slice(head).ok()?, data))
}

pub fn write(w: &mut impl Write, frame: &[u8]) -> io::Result<()> {
    w.write_all(frame)?;
    w.flush()
}
