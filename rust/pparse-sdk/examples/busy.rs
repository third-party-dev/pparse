//! For a test of the WASM host (pparse-platform/tests/wasm.rs): a plugin whose one step does as much ordinary work as its
//! node is long. An example and not a plugin crate, so that no build puts it among the plugins.
#![cfg_attr(target_arch = "wasm32", no_std)]

extern crate alloc;

use alloc::{format, vec};
use pparse_sdk::msg::*;
use pparse_sdk::cbor::Value;
use pparse_sdk::{Plugin, export_plugin};

pub struct Busy;

impl Plugin for Busy {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "busy",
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
                load_policy: LoadPolicy::Identify,
                claims: vec![],
                container: None,
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec![],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    fn new() -> Self {
        Busy
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        // Calls, memory, 64-bit numbers and an allocation each time.
        let done = (0..input.span.length).map(|n| core::hint::black_box(format!("{n:020}")).len() as u64 / 20).sum();
        Output { live: false, state: Value::Null, ops: vec![], requests: vec![], status: Status::Done(done) }
    }
}

export_plugin!(pparse_plugin_v1_busy, Busy);
