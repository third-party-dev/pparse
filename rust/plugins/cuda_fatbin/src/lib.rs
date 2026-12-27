//! The parser for bundles of code for NVIDIA GPUs (fat binaries).
//! Format notes: `docs/formats/FORMAT-cuda-fatbin.md`.
//!
//! The root is `{version}`, and its children are the images: `entry` `{name, kind, version, architecture, flags, encoded_size, decoded_size, compressed}`, whose span is the image as it is stored. An image
//! that is an ELF file (`cubin`) and not compressed has a child that the plugin `elf` reads. The kinds are `ptx`, `cubin`, or a number. Compressed images are not unpacked. What follows an entry of
//! another version than 0x101 is one child `rest`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::walk::*;
use pparse_sdk::{Plugin, Probe, export_plugin};
const MAGIC: [u8; 8] = [0x50, 0xed, 0x55, 0xba, 1, 0, 16, 0];
const COMPRESSED: u64 = 0x2000 | 0x8000;

#[derive(Default)]
struct St {
    at: u64,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St::default());
        }
        Some(St { at: StateReader::new(v, "c")?.u64()? })
    }
    fn encode(&self, _: &mut Pool) -> PV {
        PV::List(vec![PV::Str("c"), PV::int(self.at)])
    }
}

impl Walk for St {
    const CUT: &'static str = "the file ends before what the bundle says";

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        if f.get(0, 8)? != MAGIC {
            return if f.get(0, 4)? == &MAGIC[..4] { unsupported("a bundle that is not of version 1") } else { bad("the file does not begin as a bundle of GPU code") };
        }
        let end = f.u64(8)?.saturating_add(16);
        if self.at == 0 {
            out.root(PV::map(vec![("version", PV::int(1))]));
            self.at = 16;
        }
        let at = self.at;
        if at == end {
            return Ok(true);
        }
        let (kind, version, header, size) = (f.uint(at, 2)?, f.uint(at + 2, 2)?, f.u32(at + 4)?, f.u64(at + 8)?);
        if version != 0x101 {
            f.has(at, end - at)?;
            out.add(NodeTarget::SelfNode, "rest", Some((at, end - at)), PV::Null);
            return Ok(true);
        }
        if header < 16 || header.checked_add(size).is_none_or(|n| n > end - at) || size == 0 {
            return bad("an image is longer than its bundle");
        }
        let from = at + header;
        f.has(from, size)?;
        let known = match kind {
            1 => PV::Str("ptx"),
            2 => PV::Str("cubin"),
            _ => PV::int(kind),
        };
        let mut name = digits(kind);
        name.push(b'-');
        name.extend(digits(from));
        let mut value = vec![("name", out.text(&name)), ("kind", known), ("version", PV::int(version))];
        let mut packed = true;
        if header >= 64 {
            let (encoded, flags, decoded) = (f.u32(at + 16)?, f.u64(at + 40)?, f.u64(at + 56)?);
            packed = flags & COMPRESSED > 0 || encoded > 0 || decoded > 0;
            value.extend([("architecture", PV::int(f.u32(at + 28)?)), ("flags", PV::int(flags)), ("encoded_size", PV::int(encoded)), ("decoded_size", PV::int(decoded)), ("compressed", PV::Bool(packed))]);
        }
        let elf = !packed && kind == 2 && size >= 4 && f.get(from, 4)? == b"\x7fELF";
        let node = out.add(NodeTarget::SelfNode, "entry", Some((from, size)), PV::map(value));
        if elf {
            out.open(node, "elf", "", (from, size));
        }
        self.at = from + size;
        Ok(false)
    }

    fn length(&self, whole: u64) -> u64 {
        whole.min(self.at.max(16))
    }
}

#[derive(Default)]
pub struct CudaFatbin(Walker<St>);

impl Plugin for CudaFatbin {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "cuda_fatbin",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".fatbin"],
                magic: vec![(0, &MAGIC)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                judge: Some(pparse_sdk::msg::hunt::Judge::Probe),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+cuda_fatbin"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        CudaFatbin::default()
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, 8, |b| Probe::Is(b == MAGIC))
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_cuda_fatbin, CudaFatbin);
