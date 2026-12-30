//! The gif parser plugin: GIF87a and GIF89a. Format notes: docs/formats/FORMAT-gif.md.
//!
//! The root is `{version, width, height, colors}`, and has a child for each `image` `{left, top, width, height, interlaced, colors, delay}`, whose bytes are the packed picture with the lengths of its pieces,
//! and for each `comment`, `text` and `application` `{name}`. No picture is unpacked.
#![cfg_attr(not(test), no_std)]
#![deny(unsafe_code)]

extern crate alloc;

use alloc::vec;
use pparse_sdk::cbor::Value;
use pparse_sdk::live::State;
use pparse_sdk::msg::hunt::{Candidate, End, Number, Tag, Test, Verdict};
use pparse_sdk::msg::*;
use pparse_sdk::pool::*;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::*;
use pparse_sdk::{Judged, Plugin, Probe, export_plugin};

/// The signature, and the size of the screen.
const HEAD: u64 = 13;
/// So much is looked at in one go.
const READ: u64 = 32 << 10;
const NOT_ONE: &str = "this is not a GIF file";
const BLOCK: &str = "a block has a kind that GIF does not have";
const CODE: &str = "the codes of a picture have an impossible size";

fn u16le(b: &[u8], at: usize) -> u64 {
    u16::from_le_bytes([b[at], b[at + 1]]).into()
}

/// How many colors a table has that these flags announce, each of 3 bytes.
fn colors(flags: u8) -> u64 {
    if flags & 0x80 == 0 { 0 } else { 2 << (flags & 7) }
}

struct Head {
    version: &'static str,
    width: u64,
    height: u64,
    colors: u64,
}

impl Head {
    fn parse(b: &[u8]) -> Option<Head> {
        let version = match b.get(..6)? {
            b"GIF87a" => "87a",
            b"GIF89a" => "89a",
            _ => return None,
        };
        (b.len() as u64 >= HEAD).then(|| Head { version, width: u16le(b, 6), height: u16le(b, 8), colors: colors(b[10]) })
    }
    fn end(&self) -> u64 {
        HEAD + 3 * self.colors
    }
}

/// What the pieces belong to that are being passed.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    None,
    Image,
    Comment,
    Text,
    Application,
    /// Something that no node is made for.
    Other,
}

const KINDS: [Kind; 6] = [Kind::None, Kind::Image, Kind::Comment, Kind::Text, Kind::Application, Kind::Other];

struct St {
    at: u64,
    kind: Kind,
    /// Where the first of the pieces is.
    from: u64,
    /// Of the picture: left, top, width, height, interlaced, colors.
    image: [u64; 6],
    /// Hundredths of a second, plus 1.
    delay: u64,
}

impl State for St {
    fn decode(v: &Value, _: Span) -> Option<St> {
        if *v == Value::Null {
            return Some(St { at: 0, kind: Kind::None, from: 0, image: [0; 6], delay: 0 });
        }
        let mut r = StateReader::new(v, "gif")?;
        let (at, kind, from, delay) = (r.u64()?, *KINDS.get(r.u64()? as usize)?, r.u64()?, r.u64()?);
        let mut image = [0; 6];
        for n in &mut image {
            *n = r.u64()?;
        }
        Some(St { at, kind, from, image, delay })
    }
    fn encode(&self, _: &mut Pool) -> PV {
        let mut out = vec![PV::Str("gif"), PV::int(self.at), PV::int(self.kind as u64), PV::int(self.from), PV::int(self.delay)];
        out.extend(self.image.iter().map(|n| PV::int(*n)));
        PV::List(out)
    }
}

impl St {
    /// The pieces are over, and `at` is behind the zero.
    fn add(&mut self, f: &File, out: &mut Out, at: u64) -> Result<(), Stop> {
        let bytes = Some((self.from, at - self.from));
        let me = NodeTarget::SelfNode;
        match self.kind {
            Kind::Image => {
                let [left, top, width, height, interlaced, colors] = self.image;
                let mut v = vec![("left", PV::int(left)), ("top", PV::int(top)), ("width", PV::int(width)), ("height", PV::int(height)), ("interlaced", PV::Bool(interlaced == 1))];
                if colors > 0 {
                    v.push(("colors", PV::int(colors)));
                }
                if self.delay > 0 {
                    v.push(("delay", PV::int(self.delay - 1)));
                }
                self.delay = 0;
                out.add(me, "image", bytes, PV::map(v));
            }
            Kind::Comment => _ = out.add(me, "comment", bytes, PV::Null),
            Kind::Text => _ = out.add(me, "text", bytes, PV::Null),
            Kind::Application => {
                // Its first piece is a name of 8 bytes, and 3 that prove that it is this one.
                let b = f.up_to(self.from, 12)?;
                let name = if b.len() == 12 && b[0] == 11 { &b[1..] } else { &[] };
                let name = out.text(name);
                out.add(me, "application", bytes, PV::map(vec![("name", name)]));
            }
            Kind::None | Kind::Other => {}
        }
        (self.kind, self.at) = (Kind::None, at);
        Ok(())
    }
}

impl Walk for St {
    const CUT: &'static str = "the file ends before the picture does";

    fn next(&mut self, f: &File, out: &mut Out) -> Result<bool, Stop> {
        if self.at == 0 {
            let Some(h) = Head::parse(f.get(0, HEAD)?) else { return bad(NOT_ONE) };
            f.has(HEAD, h.end() - HEAD)?;
            out.root(PV::map(vec![("version", PV::Str(h.version)), ("width", PV::int(h.width)), ("height", PV::int(h.height)), ("colors", PV::int(h.colors))]));
            self.at = h.end();
            return Ok(false);
        }
        let b = f.up_to(self.at, READ)?;
        if self.kind != Kind::None {
            let mut n = 0;
            while let Some(&piece) = b.get(n) {
                n += 1 + usize::from(piece);
                if piece == 0 {
                    self.add(f, out, self.at + n as u64)?;
                    return Ok(false);
                }
            }
            if self.at + n as u64 >= f.end() {
                return Err(Miss::Cut.into());
            }
            self.at += n as u64;
            return Ok(false);
        }
        match b.first() {
            None => return Err(Miss::Cut.into()),
            Some(0x3b) => {
                self.at += 1;
                return Ok(true);
            }
            Some(0x21) => {
                let label = f.get(self.at, 2)?[1];
                self.kind = match label {
                    0xfe => Kind::Comment,
                    0x01 => Kind::Text,
                    0xff => Kind::Application,
                    _ => Kind::Other,
                };
                if let (0xf9, Some(g)) = (label, b.get(2..7).filter(|g| g[0] == 4)) {
                    self.delay = u16le(g, 2) + 1;
                }
                self.at += 2;
            }
            Some(0x2c) => {
                let h = f.get(self.at, 10)?;
                let own = colors(h[9]);
                let image = [u16le(h, 1), u16le(h, 3), u16le(h, 5), u16le(h, 7), u64::from(h[9] >> 6 & 1), own];
                let code = self.at + 10 + 3 * own;
                if !(1..=11).contains(&f.get(code, 1)?[0]) {
                    return bad(CODE);
                }
                (self.image, self.at, self.kind) = (image, code + 1, Kind::Image);
            }
            // Some programs write a zero more behind a picture.
            Some(0) => {
                self.at += 1;
                return Ok(false);
            }
            Some(_) => return bad(BLOCK),
        }
        self.from = self.at;
        Ok(false)
    }

    fn length(&self, _: u64) -> u64 {
        self.at
    }
}

#[derive(Default)]
struct Plug {
    walker: Walker<St>,
}

impl Plugin for Plug {
    fn manifest() -> Manifest<'static> {
        let size = |t: Tag<'static>| t.required(6, Number::U16Le, Test::Range(1, 0xffff)).required(8, Number::U16Le, Test::Range(1, 0xffff));
        Manifest {
            id: "gif",
            version: "0.1.0",
            kind: pparse_sdk::msg::Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: Identification {
                extensions: vec![".gif"],
                magic: vec![(0, b"GIF87a"), (0, b"GIF89a")],
                rank: Rank::Structure,
                supersedes: vec![],
                load_policy: LoadPolicy::Full,
                claims: vec![],
                container: None,
                mime: Some("image/gif"),
                tags: Some(vec![size(Tag::at("87a", 0, b"GIF87a")), size(Tag::at("89a", 0, b"GIF89a"))]),
                judge: Some(hunt::Judge::Step),
                ..Default::default()
            },
            profiles: vec![],
            unipath_drivers: vec!["ns+gif"],
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
    }

    const JUDGES: bool = true;

    /// The first block has to be one. Where the file ends is known when all of them were passed.
    fn judge(&mut self, _tag: &str, offset: u64, input: &Input) -> Judged {
        let at = offset - input.span.offset;
        judge_file(input, |f| {
            let f = f.from(at);
            let Some(h) = Head::parse(f.up_to(0, HEAD)?) else { return Ok(Verdict::No) };
            let evidence = match f.up_to(h.end(), 1)?.first() {
                Some(0x21 | 0x2c | 0x3b) => vec!["header", "block"],
                Some(_) => return Ok(Verdict::No),
                None => vec!["header", "cut"],
            };
            Ok(Verdict::Candidate(Candidate { start: offset, length: f.end(), end: End::Open, checked: h.end().min(f.end()), part: false, evidence, variant: Some(h.version) }))
        })
    }

    fn probe(&mut self, _name: &str, input: &Input) -> Probe {
        probe_head(input, HEAD, |b| Probe::Is(Head::parse(b).is_some()))
    }

    fn new() -> Self {
        Plug::default()
    }

    fn step<'a>(&'a mut self, input: &'a Input<'a>) -> Output<'a> {
        self.walker.step(input)
    }
}

export_plugin!(pparse_plugin_v1_gif, Plug);
