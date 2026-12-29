//! The uboot_env parser plugin: the variables of U-Boot, as they are stored on a flash chip or a card. Format notes: docs/formats/FORMAT-uboot.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, size, copies, current}`. Its children are an area `copy` `{index, crc32, flag}` for each copy, a `property` `{name, text}` for each variable of the current one, and the same with `[old]/` before the name for those that are different in the other copy.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod env;

use alloc::vec;
use alloc::vec::Vec;
use env::Env;
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Tag, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::judge_file;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

/// How an environment can begin, behind the checksum and the flag. The variables are sorted by their names, or in the order of the default ones, which begins with these.
const FIRST: [&[u8]; 16] = [b"arch=", b"addr", b"args", b"auto", b"baudrate=", b"board", b"boot", b"bridge", b"console=", b"eth", b"fdt", b"filesize=", b"kernel", b"load", b"mtd", b"ipaddr="];

#[derive(Default)]
struct Plug {
    files: Files<Env>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "uboot_env",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![],
                magic: FIRST.iter().flat_map(|f| [(4, *f), (5, *f)]).collect::<Vec<_>>(),
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                // One of them is in every environment.
                tags: Some(vec![Tag::anywhere("bootcmd", b"bootcmd="), Tag::anywhere("bootdelay", b"bootdelay="), Tag::anywhere("baudrate", b"baudrate=")]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+uboot-env"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge_file(input, |f| {
            let Some((c, end)) = env::around(f, offset - input.span.offset)? else { return Ok(Verdict::No) };
            let evidence = vec!["checksum", if end > c.at + c.size { "copies" } else { "texts" }];
            let length = end - c.at;
            Ok(Verdict::Candidate(Candidate { start: input.span.offset + c.at, length, end: End::Exact, checked: length, part: false, evidence, variant: None }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        match judge_file(input, |f| {
            let is = env::copy(f, 0, 4, f.end(), true)?.is_some() || env::copy(f, 0, 5, f.end(), true)?.is_some();
            Ok(if is { Verdict::Undecided("yes") } else { Verdict::No })
        }) {
            Judged::Read(r) => Probe::Read(r),
            Judged::Is(v) => Probe::Is(v != Verdict::No),
        }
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

export_plugin!(pparse_plugin_v1_uboot_env, Plug);
