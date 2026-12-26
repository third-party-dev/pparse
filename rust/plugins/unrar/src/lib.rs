//! The codec plugin for what RAR packs files with. The input is the packed data of one file, or of a chain of solid files one after
//! the other. Params: `version`, 5 or 3 (RAR 2.9 to 4); `dict`, how far back matches can reach; `files`, the packed and the unpacked
//! size of each file in turn, in one list.
#![cfg_attr(target_arch = "wasm32", no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec::Vec;
use pparse_codec::{Decoder, Out, Progress, Reader};
use pparse_rar::Rar;
use pparse_sdk::cbor::Value;
use pparse_sdk::codec::{Make, named};

#[derive(Clone)]
pub struct Codec(Rar);

impl Decoder for Codec {
    fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> Progress {
        self.0.decode(data, last, out)
    }
    fn save(&self, w: &mut Vec<u8>) {
        self.0.save(w);
    }
    fn load(&mut self, r: &mut Reader) -> Option<()> {
        self.0.load(r)
    }
}

impl Make for Codec {
    fn make(params: &[(Value, Value)]) -> Result<Self, &'static str> {
        const BAD: &str = "unrar takes a dict, files and a version";
        let Some([dict, Value::List(files), version]) = named(params, ["dict", "files", "version"]) else { return Err(BAD) };
        let int = |v: &Value| if let Value::Int(n) = v { u64::try_from(*n).ok() } else { None };
        let files = files.chunks(2).map(|f| Some((int(&f[0])?, int(f.get(1)?)?))).collect::<Option<_>>().ok_or(BAD)?;
        let version = int(version).and_then(|v| v.try_into().ok()).ok_or(BAD)?;
        Rar::new(version, files, int(dict).ok_or(BAD)?).map(Codec).map_err(|(_, why)| why)
    }
}

pparse_sdk::codec_plugin!(pparse_plugin_v1_unrar, "unrar", Codec);
