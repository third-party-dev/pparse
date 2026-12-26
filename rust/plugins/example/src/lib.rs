//! The smallest plugin: claims the extension `.example`, reads nothing and finishes at once.
//! Native builds use std; wasm32 builds are `no_std` (the SDK supplies allocator and panic handler).
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use pparse_sdk::msg::*;
use pparse_sdk::{Plugin, export_plugin};

pub struct Example;

impl Plugin for Example {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "example",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".example"],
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
        Example
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        Output { live: false, state: input.state.clone(), ops: vec![], requests: vec![], status: Status::Done(0) }
    }
}


export_plugin!(pparse_plugin_v1_example, Example);
