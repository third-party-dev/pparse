//! What the manifest of a package says about it.

use alloc::vec::Vec;
use pparse_sdk::reads::Miss;
use pparse_sdk::walk::File;

use crate::xml::{Context, END, Element, START};
use crate::{Chunk, Scalar};

const NAME: u64 = 0x0101_0003;
const MOST: usize = 4096;
const DEEPEST: u64 = 64;

#[derive(Default, Debug)]
pub struct Package {
    pub name: Option<Scalar>,
    pub version_code: Option<Scalar>,
    pub version_name: Option<Scalar>,
    pub label: Option<Scalar>,
    pub min_sdk: Option<Scalar>,
    pub target_sdk: Option<Scalar>,
    pub permissions: Vec<Vec<u8>>,
    pub features: Vec<Vec<u8>>,
}

/// An attribute by its number, or by its name if it has none.
fn find(e: &mut Element, id: u64, name: &[u8]) -> Option<Scalar> {
    let at = e.attributes.iter().position(|a| if id != 0 && a.id.is_some() { a.id == Some(id) } else { a.name == name })?;
    Some(core::mem::replace(&mut e.attributes[at].value, Scalar::Null))
}

fn add(to: &mut Vec<Vec<u8>>, name: Option<Scalar>) {
    if let Some(Scalar::Text(t)) = name {
        if to.len() < MOST && !to.contains(&t) {
            to.push(t);
        }
    }
}

/// `None` if it isn't binary XML. As Android does, this doesn't look at the type in front, which some packages change.
pub fn read(f: &File) -> Result<Option<Package>, Miss> {
    let mut p = Package::default();
    let mut c = Context::default();
    let mut at = match f.number(2, 2, false) {
        Err(Miss::Cut) => return Ok(None),
        n => n?,
    };
    let (mut depth, mut seen) = (0u64, false);
    while at >= 8 && f.has(at, 8).is_ok() {
        let Some(chunk) = Chunk::read(f, at, f.end())? else { break };
        at = chunk.end();
        if c.take(f, chunk)? {
            continue;
        }
        if chunk.kind == END {
            depth = depth.saturating_sub(1);
        }
        if chunk.kind != START {
            continue;
        }
        depth += 1;
        if depth > 3 {
            if depth > DEEPEST {
                break;
            }
            continue;
        }
        let mut e = c.element(f, chunk)?;
        let e = &mut e;
        match (depth, &e.name[..]) {
            (1, b"manifest") => {
                seen = true;
                p.name = find(e, 0, b"package");
                p.version_code = find(e, 0x0101_021b, b"android:versionCode");
                p.version_name = find(e, 0x0101_021c, b"android:versionName");
            }
            (2, b"uses-sdk") => {
                p.min_sdk = find(e, 0x0101_020c, b"android:minSdkVersion");
                p.target_sdk = find(e, 0x0101_0270, b"android:targetSdkVersion");
            }
            (2, b"uses-permission" | b"uses-permission-sdk-23") => add(&mut p.permissions, find(e, NAME, b"android:name")),
            (2, b"uses-feature") => add(&mut p.features, find(e, NAME, b"android:name")),
            (2, b"application") => p.label = find(e, 0x0101_0001, b"android:label"),
            _ => {}
        }
    }
    Ok(seen.then_some(p))
}
