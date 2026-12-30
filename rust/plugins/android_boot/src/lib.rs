//! The android_boot parser plugin: what a boot loader of Android starts, and the table of device tree overlays. Format notes: docs/formats/FORMAT-android_boot.md; what the nodes are called: spec/disks.md.
//!
//! The root is `{variant, version, page_size, board, cmdline, os_version, os_patch_level, ...}`. Its children are the area `header`, for several ramdisks or device trees the area `table`, and an `entry` `{name, size}` for each part, with the names of `unpack_bootimg`.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

mod image;

use alloc::vec;
use image::{BOOT, HEAD, Head, Image, TREES, VENDOR};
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
            id: "android_boot",
            version: "0.1.0",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![],
                magic: vec![(0, BOOT), (0, VENDOR), (0, TREES)],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: Some(Container { enumerates: true, random_access: false }),
                mime: None,
                // The number of rows is small, and so is the version.
                tags: Some(vec![Tag::at("boot", 0, BOOT), Tag::at("vendor", 0, VENDOR).required(8, Number::U32Le, Test::Range(3, 16)), Tag::at("trees", 0, TREES).required(8, Number::U32Be, Test::Range(32, 4096)).required(28, Number::U32Be, Test::Range(0, 16))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+android-boot", "ns+android-dtbo"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    /// There is no checksum, but the parts begin with something known.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        judge_file(input, |f| {
            let f = f.from(offset - input.span.offset);
            let Some(h) = Head::parse(f.up_to(0, HEAD)?) else { return Ok(Verdict::No) };
            let (right, space) = (h.confirmed(&f)?, f.end());
            let mut evidence = vec!["header"];
            evidence.extend(right.then_some("parts"));
            evidence.extend((h.end > space).then_some("cut"));
            let end = if right && h.end <= space { End::Exact } else { End::Claimed };
            Ok(Verdict::Candidate(Candidate { start: offset, length: h.end.min(space), end, checked: HEAD.min(h.end), part: false, evidence, variant: None }))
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

export_plugin!(pparse_plugin_v1_android_boot, Plug);
