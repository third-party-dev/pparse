//! The uimage parser plugin: the older images of U-Boot, with a header of 64 bytes. Format notes: docs/formats/FORMAT-uboot.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{name, type, arch, os, compression, load, entry, crtime, size}`. Its children are the area `header`, for several parts the area `table`, an `entry` `{name, size}` for each part, whose name is its number from 0 on, and for several the area `data`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod image;

use alloc::vec;
use image::{HEAD, Head, Image, MARK};
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{judge_file, probe_head};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

#[derive(Default)]
struct Plug {
    files: Files<Image>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "uimage",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".uimage"],
                magic: vec![(0, MARK)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                mime: None,
                tags: Some(vec![
                    // The system, the processor, the type and the compression.
                    Tag::at("header", 0, MARK)
                        .required(28, Number::U8, Test::Range(0, 40))
                        .required(29, Number::U8, Test::Range(0, 40))
                        .required(30, Number::U8, Test::Range(1, 60))
                        .required(31, Number::U8, Test::Range(0, 10)),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+uimage"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge_file(input, |f| {
            let at = offset - input.span.offset;
            let Some(h) = Head::parse(f.get(at, HEAD)?) else { return Ok(Verdict::No) };
            let (n, space) = (HEAD + h.size, f.end() - at);
            let mut evidence = vec!["header", if h.right { "checksum" } else { "damaged" }];
            evidence.extend((n > space).then_some("cut"));
            let end = if h.right && n <= space { End::Exact } else { End::Claimed };
            Ok(Verdict::Candidate(Candidate { start: offset, length: n.min(space), end, checked: HEAD, part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| Probe::Is(Head::parse(b).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        self.files.fixed(value);
        Ok(())
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.files.step(input)
    }
}

export_plugin!(pparse_plugin_v1_uimage, Plug);
