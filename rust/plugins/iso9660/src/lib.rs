//! The iso9660 parser plugin. Format notes: docs/formats/FORMAT-iso9660.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, views, label, system, volume_set, publisher, preparer, application, crtime, mtime, block_size, blocks, size, sessions, hybrid, free_areas, free}`. Its children are an `entry` for each file and directory of one view,
//! with its full path: by Rock Ridge if the disc has it, else by Joliet, else by the plain names. The profiles `iso9660-joliet` and `iso9660-plain` take another one. Files that only other views or earlier sessions name are in the list
//! `other_views`. Images to start from that no file has are entries, `[boot]/1-efi.img`. Then come the areas.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod boot;
mod desc;
mod record;
mod walk;

use alloc::vec;
use desc::{AREA, MARK, SECTOR};
use pparse_sdk::cbor::Value;
use pparse_sdk::fs::Files;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::udf;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use record::Record;
use walk::Iso;

#[derive(Default)]
struct Plug {
    files: Files<Iso>,
}

fn profile(name: &'static str, view: &'static str) -> Profile<'static> {
    let nothing = Identification { extensions: vec![], magic: vec![], rank: Rank::Extension, supersedes: vec![], load_policy: LoadPolicy::Full, claims: vec![], ..Default::default() };
    Profile { name, fixed: Value::Map(vec![(Value::Text("view"), Value::Text(view))]), bundle_file: None, identification: nothing }
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "iso9660",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser, Role::Map],
            identification: Identification {
                extensions: vec![".iso"],
                magic: vec![(AREA * SECTOR + 1, b"CD001")],
                rank: Rank::Structure,
                // A disc that starts from a USB stick as well has their tables in its first bytes.
                supersedes: vec!["mbr", "gpt"],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: Some("application/x-iso9660-image"),
                tags: Some(vec![Tag::at("descriptor", AREA * SECTOR, MARK).required(128, Number::U16Le, Test::In(vec![512, 1024, 2048])).required(156, Number::U8, Test::Range(34, 34))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![profile("iso9660-joliet", "joliet"), profile("iso9660-plain", "plain")],
            unipath_drivers: vec!["ns+iso9660"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    /// The root directory has to begin with a record that points to itself. In later sessions of a disc, it is not where the start of the session says, so they are no discs of their own.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let span = input.span;
        let no = Judged::Is(Verdict::No);
        let Some(start) = offset.checked_sub(AREA * SECTOR).filter(|s| *s >= span.offset) else { return no };
        let space = span.offset.saturating_add(span.length).saturating_sub(start);
        let window = |id| input.windows.iter().find(|w| w.request == id).map(|w| w.data);
        let ask = |id, at: u64, n: u64| (id, Range { source: span.source, offset: start + at.min(space), length: n.min(space - at.min(space)) });
        let head = ask(1, AREA * SECTOR, SECTOR);
        let Some(b) = window(1) else { return Judged::Read(vec![head]) };
        if b.len() < SECTOR as usize {
            return no;
        }
        let ((blocks, right), (root, same)) = (desc::both(b, 80), desc::both(b, 158));
        let block = desc::n16(b, 128);
        let (length, at) = (blocks * block, root * block);
        if !right || !same || length <= (AREA + 1) * SECTOR || at >= length {
            return no;
        }
        let cut = length > space;
        let mut evidence = vec!["descriptor"];
        let asks = vec![head, ask(2, at, 256), ask(3, AREA * SECTOR, 32 * SECTOR), ask(4, udf::FIRST * udf::SECTOR, 512)];
        let Some(r) = window(2) else { return Judged::Read(asks) };
        // On a disc that has UDF as well, that is the one to read.
        if window(3).is_some_and(|b| udf::is_marked(b).is_some()) && window(4).is_some_and(|b| udf::is_anchor(b, udf::FIRST)) {
            return no;
        }
        if at + 34 <= space {
            if !r.first().and_then(|_| Record::at(r)).is_some_and(|r| r.raw_name() == [0] && r.first() == root) {
                return no;
            }
            evidence.push("root");
        }
        evidence.extend(cut.then_some("cut"));
        let end = if cut { End::Claimed } else { End::Exact };
        Judged::Is(Verdict::Candidate(Candidate { start, length: length.min(space), end, checked: SECTOR, part: false, evidence, variant: None }))
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        let span = input.span;
        let at = (AREA * SECTOR).min(span.length);
        match input.windows.first() {
            None => Probe::Read(vec![(1, Range { source: span.source, offset: span.offset + at, length: SECTOR.min(span.length - at) })]),
            Some(w) => Probe::Is(w.data.get(1..6) == Some(b"CD001") && matches!(w.data[0], 0..=3 | 255)),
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

export_plugin!(pparse_plugin_v1_iso9660, Plug);
