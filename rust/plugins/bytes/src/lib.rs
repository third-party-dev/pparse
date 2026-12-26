//! Bytes that say nothing by themselves, such as the weights of ncnn, which another file describes: `tiny.bin#ns+bytes:` is one node with all of them as its span and the
//! value `{nbytes}`. It lets an analytic read such a file. No file is recognized as one.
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

struct St;

impl State for St {
    fn decode(_: &Value, _: Span) -> Option<St> {
        Some(St)
    }
    fn encode(&self, _: &mut Pool) -> PV {
        PV::Null
    }
}

impl Walk for St {
    const CUT: &'static str = "";

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        out.root(PV::map(vec![("nbytes", PV::int(f.end()))]));
        Ok(true)
    }
}

#[derive(Default)]
pub struct Bytes(Walker<St>);

impl Plugin for Bytes {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "bytes",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![],
                magic: vec![],
                rank: Rank::Extension,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+bytes"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Bytes::default()
    }

    fn probe(&mut self, _name: &str, _input: &Input) -> Probe {
        Probe::Is(false)
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_bytes, Bytes);
