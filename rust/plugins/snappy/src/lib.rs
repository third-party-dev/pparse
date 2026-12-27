//! The snappy codec plugin. Params: `{"format": "raw" | "framed"}`, raw by default (one block, as in a table of LevelDB).
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use pparse_codec::{Decoder, Out, Progress, Reader};
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::Make;
use pparse_snappy::{Framed, Raw};

#[derive(Clone)]
pub enum Snappy {
    Raw(Raw),
    Framed(Framed),
}

macro_rules! each {
    ($s:expr, $d:ident => $e:expr) => {
        match $s {
            Snappy::Raw($d) => $e,
            Snappy::Framed($d) => $e,
        }
    };
}

impl Decoder for Snappy {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        each!(self, d => d.decode(data, last, out))
    }
    fn boundary(&self) -> bool {
        each!(self, d => d.boundary())
    }
    fn save(&self, w: &mut alloc::vec::Vec<u8>) {
        each!(self, d => d.save(w))
    }
    fn load(&mut self, r: &mut Reader) -> Option<()> {
        each!(self, d => d.load(r))
    }
}

impl Make for Snappy {
    const VERSION: &'static str = "0.1.1";

    fn make(params: &[(Value, Value)]) -> Result<Self, &'static str> {
        match params {
            [] | [(Value::Text("format"), Value::Text("raw"))] => Ok(Snappy::Raw(Raw::default())),
            [(Value::Text("format"), Value::Text("framed"))] => Ok(Snappy::Framed(Framed::default())),
            _ => Err("snappy takes a format, raw or framed"),
        }
    }
}

pparse_sdk::codec_plugin!(pparse_plugin_v1_snappy, "snappy", Snappy);
