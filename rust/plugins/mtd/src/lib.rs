//! The mtd parser plugin: the partitions of a flash chip, as a text for the kernel or a device tree on the same chip describes them. Format notes: docs/formats/FORMAT-uboot.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{source, device, size, parts, loaders}`. Child number N is partition N, an `entry` `{index, name, read_only}`. Behind them are the areas `gap`, and a `table` `{source, device, fits, used, parts}` for each description that was found. A file is never identified as this: only a hunt or `--parser mtd` opens one so.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod parts;
mod tables;

use alloc::vec;
use parts::{Fit, Mtd, NODE, TEXT};
use pparse_sdk::cbor::Value;
use pparse_sdk::disk::Disk;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::walk::judge_file;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};
use tables::{ESP, QUALCOMM, REDBOOT};

/// How far behind the start of an environment or of a tree the description is looked for.
const AHEAD: u64 = 96 << 10;

#[derive(Default)]
struct Plug(Disk<Mtd>);

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        Manifest {
            id: "mtd",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![],
                magic: vec![],
                rank: Rank::Structure,
                // In a hunt, the hits at one place are looked at in this order. The description is in one of these, and nobody looks into them once they are found.
                supersedes: vec!["fdt", "uboot_env"],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: true }),
                mime: None,
                tags: Some(vec![
                    // A row of the ESP32: the kind of part, and places that are multiples of a sector, below 128 MiB.
                    Tag::anywhere("esp32", ESP).required(4, Number::U32Le, Test::Multiple(4096)).required(4, Number::U32Le, Test::Range(4096, 1 << 27)).required(8, Number::U32Le, Test::Range(1, 1 << 27)).required(12, Number::U8, Test::Range(33, 126)),
                    // The version, and the number of parts.
                    Tag::anywhere("qualcomm", QUALCOMM).required(8, Number::U32Le, Test::Range(3, 4)).required(12, Number::U32Le, Test::Range(1, 48)),
                    Tag::anywhere("redboot", REDBOOT),
                    Tag::anywhere("text", TEXT),
                    Tag::anywhere("node", NODE),
                    Tag::anywhere("tree", &[0xd0, 0x0d, 0xfe, 0xed]),
                    Tag::anywhere("bootcmd", b"bootcmd="),
                    Tag::anywhere("bootdelay", b"bootdelay="),
                    Tag::anywhere("baudrate", b"baudrate="),
                ]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["dev+mtd"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    fn judge(&mut self, tag: &str, offset: u64, input: &Input) -> Judged {
        judge_file(input, |f| {
            let (hit, whole) = (offset - input.span.offset, f.end());
            let table = match tag {
                // Of a table, the first row counts.
                "esp32" if hit >= 32 && f.up_to(hit - 32, 32)?.starts_with(ESP) => return Ok(Verdict::No),
                "esp32" => Some(tables::esp(f, hit, None)?),
                "qualcomm" => Some(tables::qualcomm(f, hit, None)?),
                "redboot" => Some(tables::redboot(f, hit, None)?),
                _ => None,
            };
            if let Some(t) = table {
                let Some((start, d)) = t else { return Ok(Verdict::No) };
                let space = whole - start;
                // An image for a chip can end behind its last part.
                let end = d.end().max(if d.chip <= space { d.chip } else { 0 });
                let fit = d.fit(space);
                let rest = d.parts.iter().any(|p| p.size.is_none());
                if fit == Fit::No && end <= space && !rest {
                    return Ok(Verdict::No);
                }
                let mut evidence = vec!["whole", "table"];
                evidence.extend((end > space).then_some("cut"));
                let (length, end) = if rest || end > space { (space, End::Claimed) } else { (end, End::Exact) };
                return Ok(Verdict::Candidate(Candidate { start: input.span.offset + start, length, end, checked: length, part: false, evidence, variant: Some(d.source.into()) }));
            }
            let (mark, ahead) = match tag {
                "text" => (TEXT, 1),
                "node" => (NODE, 1),
                "tree" => (NODE, AHEAD),
                _ => (TEXT, 16 << 10),
            };
            let at = if ahead == 1 {
                Some(hit)
            } else {
                let b = f.up_to(hit, ahead)?;
                b.windows(mark.len()).position(|w| w == mark).map(|i| hit + i as u64)
            };
            let Some(at) = at else { return Ok(Verdict::No) };
            let all = if mark == NODE { parts::node(f, at)?.into_iter().collect() } else { parts::text(f, at)? };
            for d in all {
                let fit = d.fit(whole);
                if fit == Fit::No {
                    continue;
                }
                let marks = d.marks(f)? > 0;
                if fit != Fit::Exact && !marks && !d.is_home(whole) {
                    continue;
                }
                let (length, end) = match fit {
                    Fit::Smaller => (d.end(), End::Claimed),
                    Fit::Rest => (whole, End::Claimed),
                    _ => (whole, End::Exact),
                };
                let mut evidence = vec!["whole", "partitions"];
                evidence.extend((fit == Fit::Exact).then_some("size"));
                evidence.extend(marks.then_some("marks"));
                return Ok(Verdict::Candidate(Candidate { start: input.span.offset, length, end, checked: length, part: false, evidence, variant: None }));
            }
            Ok(Verdict::No)
        })
    }

    fn probe(&mut self, _name: &str, _: &Input) -> Probe {
        Probe::Is(false)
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

export_plugin!(pparse_plugin_v1_mtd, Plug);
