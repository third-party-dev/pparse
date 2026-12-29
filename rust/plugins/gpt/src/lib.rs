//! The gpt parser plugin: the partition table of today's disks, with its copy at the end. Format notes: docs/formats/FORMAT-gpt.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{guid, sector_size, parts, first, second}`: `first` and `second` say whether the two tables are `right`, `damaged`, `missing` or `cut`, and the second one also whether it `differs`. If the first one is not right, the
//! second one is read, with an error on the root. Child number N is partition N: an `entry` `{index, guid, type, type_name, label, attributes}` whose span is the partition.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod guid;
mod judge;
mod table;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::Disk;
use pparse_sdk::msg::hunt::{Number, Tag, Test};
use pparse_sdk::msg::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use table::{Gpt, HEADER, Head, MARK, SECTORS};

/// The mark of the table for old programs.
const BOOT: &[u8] = &[0x55, 0xaa];

#[derive(Default)]
struct Plug(Disk<Gpt>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "gpt",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![],
                // The second one is for a disk whose first table is gone: the probe looks at its end.
                magic: vec![(512, MARK), (4096, MARK), (510, BOOT)],
                rank: Rank::Structure,
                supersedes: vec!["mbr"],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![
                    // The size of the header, and that of a row.
                    Tag::anywhere("header", MARK).required(12, Number::U32Le, Test::Range(HEADER as u64, 4096)).required(84, Number::U32Le, Test::Range(128, 4096)).required(84, Number::U32Le, Test::Multiple(8)),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+gpt"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge::judge(offset, input)
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: span.offset + at.min(span.length), length: n.min(span.length - at.min(span.length)) });
        let window = |id| input.windows.iter().find(|w| w.request == id).map_or(&[][..], |w| w.data);
        let start = ask(1, 0, 4096 + 512);
        if input.windows.is_empty() {
            return Probe::Read(vec![start]);
        }
        let b = window(1);
        let header = |b: Option<&[u8]>| b.is_some_and(|b| Head::parse(b).is_some());
        if SECTORS.iter().any(|s| header(b.get(*s as usize..))) {
            return Probe::Is(true);
        }
        if SECTORS.iter().map(|s| *s as usize).any(|s| b.len() < s + HEADER && b.get(s..).is_some_and(|b| b.starts_with(MARK))) {
            return Probe::Unknown;
        }
        // A header that is damaged or cut is not nothing, and a row of the table for old programs says that this is a disk with GPT.
        if !SECTORS.iter().any(|s| b.get(*s as usize..).is_some_and(|b| b.starts_with(MARK))) && ![450, 466, 482, 498].iter().any(|at| b.get(*at) == Some(&0xee)) {
            return Probe::Is(false);
        }
        if input.windows.len() == 1 {
            let ends = SECTORS.iter().zip(2..).filter(|(s, _)| span.length >= 4 * *s).map(|(s, id)| ask(id, (span.length / s - 1) * s, 512));
            return Probe::Read([start].into_iter().chain(ends).collect());
        }
        Probe::Is([2, 3].iter().any(|id| header(Some(window(*id)))))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn fixed(&mut self, _: &Value<'_>) -> Result<(), StepError<'static>> {
        Ok(())
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.0.step(input)
    }
}

export_plugin!(pparse_plugin_v1_gpt, Plug);
