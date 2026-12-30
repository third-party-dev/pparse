//! The rtime codec plugin: the compressions that only JFFS2 has. Params: `{"format": F}`.
//!
//! * `rtime` ends with its input.
//! * `dynrubin` and `rubinmips` have no end: up to 16 bits are filled with zeros, so a few bytes can follow that belong to nothing. JFFS2 knows how many there are.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use pparse_rtime::{Format, Rtime};
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::Make;

/// The decoder is of another crate.
#[derive(Clone)]
pub struct Plugin(Rtime);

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
        let format = match params {
            [] | [(Value::Text("format"), Value::Text("rtime"))] => Format::Rtime,
            [(Value::Text("format"), Value::Text("dynrubin"))] => Format::Dynamic,
            [(Value::Text("format"), Value::Text("rubinmips"))] => Format::Mips,
            _ => return Err("rtime takes a format: rtime, dynrubin or rubinmips"),
        };
        Ok(Plugin(Rtime::new(format)))
    }
}

pparse_sdk::codec_plugin!(pparse_plugin_v1_rtime, "rtime", Plugin);
