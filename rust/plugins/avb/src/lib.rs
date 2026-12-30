//! The avb parser plugin: Android's verified boot. Format notes: docs/formats/FORMAT-avb.md; what the nodes are called: spec/disks.md.
//!
//! The root of a description is `{variant, version, algorithm, rollback_index, ...}`, with a `node` or a `property` for each descriptor. That of a partition with a footer is `{variant, version, size, vbmeta_offset, vbmeta_size}`, with the entries `image` and `vbmeta`. Nothing is verified.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod meta;

use alloc::vec;
use meta::{FOOT, FOOTER, HEAD, Head, META, Meta};
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Tag, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::{judge_file, probe_head};
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

#[derive(Default)]
struct Plug {
    files: Files<Meta>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "avb",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![],
                magic: vec![(0, META)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![Tag::at("vbmeta", 0, META), Tag::at("footer", 0, FOOTER)]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+avb"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    /// A footer doesn't say where its partition begins, so it is a finding of its own.
    fn judge(&mut self, tag: &str, offset: u64, input: &Input) -> Judged {
        judge_file(input, |f| {
            let f = f.from(offset - input.span.offset);
            let (length, word) = if tag == "footer" {
                let b = f.get(0, FOOT)?;
                if b[36..].iter().any(|c| *c != 0) {
                    return Ok(Verdict::No);
                }
                (FOOT, "footer")
            } else {
                let Some(h) = Head::parse(f.get(0, HEAD)?) else { return Ok(Verdict::No) };
                (h.size, "header")
            };
            let mut evidence = vec![word];
            evidence.extend((length > f.end()).then_some("cut"));
            let end = if length <= f.end() { End::Exact } else { End::Claimed };
            Ok(Verdict::Candidate(Candidate { start: offset, length: length.min(f.end()), end, checked: if word == "footer" { FOOT } else { HEAD }, part: false, evidence, variant: None }))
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

export_plugin!(pparse_plugin_v1_avb, Plug);
