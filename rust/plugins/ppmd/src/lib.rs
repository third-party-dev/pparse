//! The PPMd codec plugin, for what 7z stores with it. Params: `props`, the five bytes that describe the stream, and `size`, the
//! length of the text.
#![cfg_attr(target_arch = "wasm32", no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use pparse_codec::{Decoder, Out, Progress, Reader};
use pparse_ppmd::Ppmd;
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::{Make, named};

#[derive(Clone)]
pub struct Codec(Ppmd);

impl Decoder for Codec {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        self.0.decode(data, last, out)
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
        let Some([Value::Bytes(props), Value::Int(size)]) = named(params, ["props", "size"]) else { return Err("ppmd takes props and a size") };
        let size = u64::try_from(*size).map_err(|_| "ppmd takes props and a size")?;
        Ppmd::new(props, size).map(Codec).map_err(|(_, why)| why)
    }
}

pparse_sdk::codec_plugin!(pparse_plugin_v1_ppmd, "ppmd", Codec);
