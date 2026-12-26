//! The bzip2 codec plugin. It has no parameters.
#![cfg_attr(target_arch = "wasm32", no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use pparse_bzip2::Bzip2;
use pparse_codec::{Decoder, Out, Progress, Reader};
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::Make;

#[derive(Clone, Default)]
pub struct Codec(Bzip2);

impl Decoder for Codec {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        self.0.decode(data, last, out)
    }
    fn boundary(&self) -> bool {
        self.0.boundary()
    }
    fn save(&self, w: &mut alloc::vec::Vec<u8>) {
        self.0.save(w);
    }
    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.0.load(r)
    }
}

impl Make for Codec {
    fn make(params: &[(Value, Value)]) -> Result<Self, &'static str> {
        if params.is_empty() { Ok(Codec::default()) } else { Err("bzip2 takes no parameters") }
    }
}

pparse_sdk::codec_plugin!(pparse_plugin_v1_bzip2, "bzip2", Codec);
