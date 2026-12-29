//! The grammar of unipaths, the paths a user writes to say which object they mean (spec/unipath.md). The
//! driver's `Resolver` follows them.

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

/// The path is not well formed, or does not lead to anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnipathError {
    /// The URL it failed at; may be empty.
    pub part: String,
    pub message: String,
}

impl UnipathError {
    pub fn new(part: &str, message: impl Into<String>) -> Self {
        UnipathError { part: part.to_owned(), message: message.into() }
    }

    /// The error as one line.
    pub fn text(&self) -> String {
        if self.part.is_empty() { self.message.clone() } else { format!("{}: {}", self.part, self.message) }
    }
}

pub(crate) type Result<T> = core::result::Result<T, UnipathError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    File,
    Dat,
    Dev,
    Ns,
}

impl PartKind {
    pub const fn name(self) -> &'static str {
        match self {
            PartKind::File => "file",
            PartKind::Dat => "dat",
            PartKind::Dev => "dev",
            PartKind::Ns => "ns",
        }
    }
}

/// One URL of a chain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub kind: PartKind,
    /// Empty for a file and a bare `dat`.
    pub driver: String,
    pub name: Vec<u8>,
    /// The keys of the driver itself, in the order written.
    pub native: Vec<(String, String)>,
    /// The `id.`, `is.`, `hint.` and `cred.` keys.
    pub filters: Vec<(String, String)>,
    pub text: String,
}

impl Part {
    pub fn ids(&self) -> impl Iterator<Item = (&str, &str)> {
        self.filters.iter().filter_map(|(k, v)| Some((k.strip_prefix("id.")?, v.as_str())))
    }

    pub fn id(&self, key: &str) -> Option<&str> {
        self.ids().find(|(k, _)| *k == key).map(|(_, v)| v)
    }
}

fn unquote(s: &str, part: &str) -> Result<Vec<u8>> {
    let raw = s.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    let digit = |i: usize| raw.get(i).and_then(|c| (*c as char).to_digit(16));
    while i < raw.len() {
        if raw[i] == b'%' {
            let (Some(a), Some(b)) = (digit(i + 1), digit(i + 2)) else {
                return Err(UnipathError::new(part, "a % needs two hex digits after it"));
            };
            out.push((a * 16 + b) as u8);
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    Ok(out)
}

fn text(s: &str, part: &str) -> Result<String> {
    String::from_utf8(unquote(s, part)?).map_err(|_| UnipathError::new(part, "a query is UTF-8 text"))
}

/// Read one URL.
pub fn parse_part(url: &str) -> Result<Part> {
    let fail = |m: String| Err(UnipathError::new(url, m));
    let Some((scheme, rest)) = url.split_once(':') else { return fail("not a URL: it has no scheme".into()) };
    let (mut path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (mut native, mut filters) = (Vec::new(), Vec::new());
    for item in query.split('&').filter(|_| !query.is_empty()) {
        let (key, value) = item.split_once('=').unwrap_or((item, ""));
        let (key, value) = (text(key, url)?, text(value, url)?);
        if ["id.", "is.", "hint.", "cred."].iter().any(|p| key.starts_with(p)) {
            filters.push((key, value));
        } else {
            native.push((key.strip_prefix('~').unwrap_or(&key).to_string(), value));
        }
    }
    if scheme == "file" {
        for host in ["//localhost/", "///"] {
            if path.starts_with(host) {
                path = &path[host.len() - 1..];
                break;
            }
        }
        if !path.starts_with('/') || path.starts_with("//") {
            return fail("a file URL holds an absolute path: file:///dir/name".into());
        }
        if let Some((k, _)) = native.first() {
            return fail(format!("a file URL has no key {k}"));
        }
        return Ok(Part { kind: PartKind::File, driver: String::new(), name: unquote(path, url)?, native, filters, text: url.to_owned() });
    }
    let (kind, driver) = match scheme.split_once('+') {
        None if scheme == "dat" => (PartKind::Dat, ""),
        Some(("dat", d)) if !d.is_empty() => (PartKind::Dat, d),
        Some(("dev", d)) if !d.is_empty() => (PartKind::Dev, d),
        Some(("ns", d)) if !d.is_empty() => (PartKind::Ns, d),
        _ => return fail(format!("pparse opens file:, dat+CODEC:, dev+FORMAT: and ns+FORMAT: parts, not {scheme}:")),
    };
    if !path.is_empty() && !path.starts_with('/') {
        return fail("the path of a part begins with /".into());
    }
    let name = unquote(path.get(1..).unwrap_or(""), url)?;
    if kind != PartKind::Ns && !name.is_empty() {
        return fail(format!("a {} part has no name: its path is /", kind.name()));
    }
    if let Some((k, _)) = native.first() {
        if driver.is_empty() {
            return fail(format!("dat has no key {k}"));
        }
        if (kind, driver) != (PartKind::Dat, "slice") {
            return fail(format!("{}+{driver} has no key {k}", kind.name()));
        }
    }
    Ok(Part { kind, driver: driver.to_owned(), name, native, filters, text: url.to_owned() })
}

fn has_scheme(s: &str) -> bool {
    s.split_once(':').is_some_and(|(head, _)| {
        head.starts_with(|c: char| c.is_ascii_alphabetic()) && head.bytes().all(|c| c.is_ascii_alphanumeric() || b"+.-".contains(&c))
    })
}

/// The driver of a first part that a source gives (spec/source.md). Its name is the locator, with the slice behind it if there is one.
pub const SOURCE: &str = "source";

/// Whether the first part is for a source: it has a scheme that pparse doesn't open by itself.
pub fn is_source(url: &str) -> bool {
    has_scheme(url) && url.split_once(':').is_some_and(|(s, _)| !["file", "http", "https", "dat", "ns"].contains(&s.split('+').next().unwrap_or(s)))
}

/// The range of `dat+slice:/?offset=N&length=N`, whatever other keys it has.
pub fn slice_of(p: &Part) -> Option<(u64, u64)> {
    let key = |k: &str| p.native.iter().find(|(n, _)| n == k).and_then(|(_, v)| decimal(v.as_bytes()));
    if (p.kind, p.driver.as_str(), p.native.len()) == (PartKind::Dat, "slice", 2) { Some((key("offset")?, key("length")?)) } else { None }
}

/// The parts of a unipath, given as one string joined with `#`, as a list of URLs, or as a mix. A first part
/// without a scheme is a path as the file system spells it; an `http:` or `https:` URL is read from its server.
pub fn parse_unipath(chain: &[&str]) -> Result<Vec<Part>> {
    let mut parts: Vec<Part> = Vec::new();
    for (i, url) in chain.iter().flat_map(|c| c.split('#')).enumerate() {
        // A first part without a scheme is a path; an `http:` or `https:` URL is a resource read in byte ranges, as it is written.
        let p = if i == 0 && is_source(url) {
            let name = url.as_bytes().to_vec();
            Part { kind: PartKind::File, driver: SOURCE.into(), name, native: Vec::new(), filters: Vec::new(), text: url.to_owned() }
        } else if i == 0 && (!has_scheme(url) || url.starts_with("http://") || url.starts_with("https://")) {
            let name = url.as_bytes().to_vec();
            Part { kind: PartKind::File, driver: String::new(), name, native: Vec::new(), filters: Vec::new(), text: url.to_owned() }
        } else {
            parse_part(url)?
        };
        if i == 0 && (p.kind != PartKind::File || p.name.is_empty()) {
            return Err(UnipathError::new(url, "a unipath starts at a file"));
        }
        if i > 0 && p.kind == PartKind::File {
            return Err(UnipathError::new(url, "a file can only be the first part"));
        }
        if let [first] = &mut parts[..] {
            // An address means nothing without its memory: they are one part.
            if first.driver == SOURCE && i == 1 && p.driver == "slice" {
                let Some((offset, length)) = slice_of(&p) else { return Err(UnipathError::new(url, "a slice has one offset and one length, both decimal")) };
                first.name.extend_from_slice(format!("#dat+slice:/?offset={offset}&length={length}").as_bytes());
                first.text = format!("{}#{url}", first.text);
                first.filters = p.filters;
                continue;
            }
        }
        parts.push(p);
    }
    if parts.is_empty() {
        return Err(UnipathError::new("", "a unipath starts at a file"));
    }
    Ok(parts)
}

/// A number as a path writes it: decimal, no sign, no leading zeros.
pub(crate) fn decimal(s: &[u8]) -> Option<u64> {
    if s.is_empty() || !s.iter().all(u8::is_ascii_digit) || (s.len() > 1 && s[0] == b'0') {
        return None;
    }
    core::str::from_utf8(s).ok()?.parse().ok()
}
