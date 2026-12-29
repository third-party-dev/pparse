//! The lzo codec plugin. Params: `{"most": N}` or none. A stream that makes more than N bytes is malformed: a file system knows how large its blocks are.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use pparse_lzo::Lzo;
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::Make;

/// The decoder is of another crate.
#[derive(Clone)]
pub struct Plugin(Lzo);

impl pparse_codec::Decoder for Plugin {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut pparse_codec::Out) -> pparse_codec::Progress {
        self.0.decode(data, last, out)
    }
    fn save(&self, w: &mut alloc::vec::Vec<u8>) {
        self.0.save(w)
    }
    fn load(&mut self, r: &mut pparse_codec::Reader) -> Option<()> {
        self.0.load(r)
    }
}

impl Make for Plugin {
    const VERSION: &'static str = "0.1.0";

    fn make(params: &[(Value, Value)]) -> Result<Self, &'static str> {
        let most = match params {
            [] => None,
            [(Value::Text("most"), Value::Int(n))] => Some(u64::try_from(*n).map_err(|_| "lzo: most is a number of bytes")?),
            _ => return Err("lzo takes most, a number of bytes"),
        };
        Ok(Plugin(Lzo::new(most)))
    }
}

pparse_sdk::codec_plugin!(pparse_plugin_v1_lzo, "lzo", Plugin);
