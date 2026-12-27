//! Identities (spec/identity.md): the UUIDs by which an index across many parses refers to things.
//!
//! Data is identified by what it is (its digest), a node by the parse that made it, and a path can be turned into
//! a locator, which says where something was looked for and not what it is.

use crate::store::NodeRef;
use crate::unipath::{Part, PartKind, Result, SOURCE, parse_unipath};
use alloc::string::String;
use alloc::vec::Vec;
use alloc::{format, vec};
pub use pparse_digest::Uuid;

/// `uuid5(NAMESPACE_URL, "unipath:")`: the namespace of data and locators.
pub const NAMESPACE: Uuid = Uuid([0x3a, 0x4b, 0x0e, 0xf0, 0x11, 0xe0, 0x56, 0x1a, 0x9d, 0x6d, 0xf4, 0x14, 0xd8, 0xd5, 0x02, 0xf9]);

/// The UUID of a piece of data, from the SHA-256 of its (decoded) bytes. Equal bytes have equal ids wherever they are.
pub fn data_id(sha256: &[u8; 32]) -> Uuid {
    let hex: String = sha256.iter().map(|b| format!("{b:02x}")).collect();
    Uuid::v5(NAMESPACE, format!("sha256:{hex}").as_bytes())
}

/// The UUID of a node: from the id of its parse and its row, so that nothing has to be kept per node.
pub fn node_id(parse: Uuid, r: NodeRef) -> Uuid {
    Uuid::v5(parse, format!("{}.{}", r.id, r.generation).as_bytes())
}

/// The UUID of a canonical path (see [`canonical`]).
pub fn locator(canonical: &str) -> Uuid {
    Uuid::v5(NAMESPACE, canonical.as_bytes())
}

/// The one spelling of a unipath that a locator is made from. A relative path starts at `folder`, an absolute path.
pub fn canonical(chain: &[&str], folder: &[u8]) -> Result<String> {
    let parts = parse_unipath(chain)?;
    let mut out = vec![];
    for (i, p) in parts.iter().enumerate() {
        let keys = keys(p);
        if p.kind == PartKind::Dat && p.driver.is_empty() && keys.is_empty() {
            continue; // it only holds checks: it selects nothing
        }
        let mut s = match p.kind {
            PartKind::File if p.driver == SOURCE => String::from_utf8_lossy(&p.name).into_owned(),
            PartKind::File if i == 0 && (p.name.starts_with(b"http://") || p.name.starts_with(b"https://")) => web(&p.text),
            PartKind::File => {
                let mut path = if p.name.starts_with(b"/") { vec![] } else { [folder, b"/"].concat() };
                path.extend_from_slice(&p.name);
                let mut s = String::from("file://");
                for step in path.split(|c| *c == b'/').filter(|s| !s.is_empty() && *s != b".") {
                    s.push('/');
                    quote(&mut s, step, b"");
                }
                s
            }
            kind => {
                let mut s = String::from(kind.name());
                if !p.driver.is_empty() {
                    s.push('+');
                    s.push_str(&p.driver);
                }
                s.push_str(":/");
                quote(&mut s, &p.name, b"/");
                s
            }
        };
        if !keys.is_empty() {
            s.push('?');
            s.push_str(&keys.join("&"));
        }
        out.push(s);
    }
    Ok(out.join("#"))
}

/// The keys that choose an object, sorted: `id.*` and those of the driver, without the ones that only say the default.
fn keys(p: &Part) -> Vec<String> {
    let ids = p.filters.iter().filter(|(k, v)| k.starts_with("id.") && (k.as_str(), v.as_str()) != ("id.occurrence", "last"));
    let mut keys: Vec<String> = ids
        .chain(&p.native)
        .map(|(k, v)| {
            let mut s = String::new();
            quote(&mut s, k.as_bytes(), b"");
            s.push('=');
            quote(&mut s, v.as_bytes(), b"");
            s
        })
        .collect();
    keys.sort();
    keys
}

/// A web address with its scheme and host in lowercase and without the port that the scheme has anyway.
fn web(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let at = rest.find(['/', '?']).unwrap_or(rest.len());
    let host = rest[..at].to_ascii_lowercase();
    let host = host.strip_suffix(if scheme == "http" { ":80" } else { ":443" }).unwrap_or(&host);
    format!("{scheme}://{host}{}{}", if rest[at..].starts_with('/') { "" } else { "/" }, &rest[at..])
}

/// Bytes as a part of a URL has them: letters, digits, `-._~` and those in `keep` as they are.
pub fn quote(out: &mut String, raw: &[u8], keep: &[u8]) {
    for &b in raw {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || keep.contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
}
