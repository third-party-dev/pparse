//! The codec plugin for everything around LZMA. `format` says what the input is:
//!
//! * `alone`: a `.lzma` file. `xz`: an xz file. `xz-block`: one block of it, with `check`, the number of its checksum.
//! * `raw`: an LZMA stream with `props`, the five bytes that describe it, and `size`, how long the text is (or a mark ends it).
//!   `micro`: MicroLZMA, as EROFS has it, with `size` and `dictionary`, how large its dictionary is.
//!   `raw2`: an LZMA2 stream with `props`, the byte that says how large its dictionary is.
//! * `filter`: data that is not compressed but went through a filter, with `filter`, its number in xz, and `props`, the bytes about it.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use pparse_codec::{Decoder, Out, Progress, Reader};
use pparse_lzma::{Filter, Lzma, Lzma2, Xz};
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::Make;

#[derive(Clone)]
pub enum Codec {
    Lzma(Lzma),
    Lzma2(Lzma2),
    Xz(Xz),
    Filter(Filter),
}

macro_rules! each {
    ($s:expr, $d:ident => $e:expr) => {
        match $s {
            Codec::Lzma($d) => $e,
            Codec::Lzma2($d) => $e,
            Codec::Xz($d) => $e,
            Codec::Filter($d) => $e,
        }
    };
}

impl Decoder for Codec {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        each!(self, d => d.decode(data, last, out))
    }
    fn boundary(&self) -> bool {
        each!(self, d => d.boundary())
    }
    fn save(&self, w: &mut alloc::vec::Vec<u8>) {
        each!(self, d => Decoder::save(d, w))
    }
    fn load(&mut self, r: &mut Reader) -> Option<()> {
        each!(self, d => d.load(r))
    }
}

impl Make for Codec {
    const VERSION: &'static str = "0.1.1";

    fn make(params: &[(Value, Value)]) -> Result<Self, &'static str> {
        let (mut format, mut props, mut numbers) = ("alone", &[][..], [None; 4]);
        for (k, v) in params {
            match (k, v) {
                (Value::Text("format"), Value::Text(f)) => format = f,
                (Value::Text("props"), Value::Bytes(b)) => props = b,
                (Value::Text(k), Value::Int(n)) if u64::try_from(*n).is_ok() => match ["size", "check", "filter", "dictionary"].iter().position(|x| x == k) {
                    Some(i) => numbers[i] = Some(*n as u64),
                    None => return Err("lzma does not know one of its parameters"),
                },
                _ => return Err("lzma does not know one of its parameters"),
            }
        }
        let [size, check, filter, dictionary] = numbers;
        match format {
            "alone" => Some(Codec::Lzma(Lzma::alone())),
            "raw" => Lzma::raw(props, size).map(Codec::Lzma),
            "micro" => size.zip(dictionary.and_then(|n| u32::try_from(n).ok())).map(|(size, n)| Codec::Lzma(Lzma::micro(n, size))),
            "raw2" => props.first().and_then(|b| Lzma2::new(*b)).map(Codec::Lzma2),
            "xz" => Some(Codec::Xz(Xz::default())),
            "xz-block" => check.and_then(|n| Xz::block(n.min(255) as u8)).map(Codec::Xz),
            "filter" => filter.and_then(|n| Filter::numbered(n, props)).map(Codec::Filter),
            _ => return Err("lzma does not know this format"),
        }
        .ok_or("the parameters do not fit the format")
    }
}

pparse_sdk::codec_plugin!(pparse_plugin_v1_lzma, "lzma", Codec);
