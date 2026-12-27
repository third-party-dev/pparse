//! The zstd codec plugin. Params: `{"dictionary": bytes}` for data that needs one.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use pparse_codec::{Decoder, Out, Progress, Reader};
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::Make;
use pparse_zstd::{Dictionary, Zstd};

#[derive(Clone)]
pub struct Codec(Zstd);

impl Decoder for Codec {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        self.0.decode(data, last, out)
    }
    fn boundary(&self) -> bool {
        self.0.boundary()
    }
    fn save(&self, w: &mut alloc::vec::Vec<u8>) {
        self.0.save(w)
    }
    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.0.load(r)
    }
}

impl Make for Codec {
    const VERSION: &'static str = "0.1.1";

    fn make(params: &[(Value, Value)]) -> Result<Self, &'static str> {
        match params {
            [] => Ok(Codec(Zstd::default())),
            [(Value::Text("dictionary"), Value::Bytes(b))] => Dictionary::new(b).map(|d| Codec(Zstd::with(d))).ok_or("the zstd dictionary is not valid"),
            _ => Err("zstd takes nothing but a dictionary"),
        }
    }
}

pparse_sdk::codec_plugin!(pparse_plugin_v1_zstd, "zstd", Codec);
