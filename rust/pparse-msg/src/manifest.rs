//! Plugin manifest (cddl/manifest.cddl).

use crate::codec::*;
use crate::hunt::{Judge, Tag, dec_mime, dec_tags, enc_tag};
use crate::{Error, Result};
use alloc::vec::Vec;
use pparse_cbor::{Decoder, Limits, Value};

names!(Kind, KINDS, [Native = "native", Wasm = "wasm", Rpc = "rpc", Static = "static"]);
names!(Role, ROLES, [Parser = "parser", Codec = "codec", Resolver = "resolver", Fields = "fields", Map = "map"]);
names!(Rank, RANKS, [Extension = "extension", Magic = "magic", Structure = "structure"]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadPolicy {
    Identify,
    Lazy,
    Depth(u64),
    Full,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim<'a> {
    pub anchor: &'a str,
    pub members: Vec<(&'a str, &'a str)>,
    pub required: Vec<&'a str>,
    pub parts: Option<Parts<'a>>,
    /// The kind of the nodes that lead to more names in another file (spec/unipath.md, "Names in a tree of files").
    pub tree: Option<&'a str>,
    /// Files whose names fit are members, and the roles are no fields (spec/hunting.md, "Relating findings").
    pub by_name: bool,
    /// What belongs together says so itself (spec/hunting.md, "Relating findings").
    pub by_id: Option<ById<'a>>,
}

/// The fields of a root that say which others it belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ById<'a> {
    pub id: &'a str,
    /// A number that is higher in what was written later.
    pub age: Option<&'a str>,
    pub group: &'a str,
    /// The ids of all of them.
    pub needs: &'a str,
}

/// Files with numbered names that are one thing (spec/unipath.md, "Files in numbered parts").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Parts<'a> {
    /// How the file name ends, with `#` for the digits of the part's number and of how many there are.
    pub name: &'a str,
    /// The objects in the file that say the same, and what the first one says about its number.
    pub number: &'a str,
    pub first: u64,
    pub count: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Container {
    pub enumerates: bool,
    pub random_access: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identification<'a> {
    pub extensions: Vec<&'a str>,
    pub magic: Vec<(u64, &'a [u8])>,
    pub rank: Rank,
    pub supersedes: Vec<&'a str>,
    pub load_policy: LoadPolicy,
    pub claims: Vec<Claim<'a>>,
    pub container: Option<Container>,
    /// For hunting (spec/hunting.md): `None` gives an entry the tags of its `magic`, and an empty list none.
    pub tags: Option<Vec<Tag<'a>>>,
    /// Who can judge a hit.
    pub judge: Option<Judge>,
    /// Older names that find the entry, too.
    pub aliases: Vec<&'a str>,
    pub mime: Option<&'a str>,
}

/// Nothing to identify it by. A manifest names what it has, and takes the rest from here.
impl Default for Identification<'_> {
    fn default() -> Self {
        Identification {
            extensions: Vec::new(),
            magic: Vec::new(),
            rank: Rank::Extension,
            supersedes: Vec::new(),
            load_policy: LoadPolicy::Lazy,
            claims: Vec::new(),
            container: None,
            tags: None,
            judge: None,
            aliases: Vec::new(),
            mime: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile<'a> {
    pub name: &'a str,
    /// Fixed state; `Value::Null` when there is none.
    pub fixed: Value<'a>,
    pub bundle_file: Option<&'a str>,
    pub identification: Identification<'a>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub kind: Kind,
    pub abi_version: u64,
    pub architecture: Option<&'a str>,
    pub roles: Vec<Role>,
    pub identification: Identification<'a>,
    pub profiles: Vec<Profile<'a>>,
    pub unipath_drivers: Vec<&'a str>,
    pub value_layout_cddl: Option<&'a str>,
    pub runtime_requirements: Vec<&'a str>,
    /// For a codec: how many inputs it takes at most. 1 is not written.
    pub inputs: u64,
    /// For a parser: the names of what a host can give it beside its file (`earlier`, `shapes`, `volumes`). None is not written.
    pub takes: Vec<&'a str>,
}

fn opt_text<'a>(d: &mut Decoder<'a>) -> Result<Option<&'a str>> {
    if null(d)? { Ok(None) } else { Ok(Some(d.text()?)) }
}

fn w_opt_text(out: &mut Vec<u8>, s: &Option<&str>) {
    w_opt(out, s, |o, t| w_text(o, t));
}

fn texts<'a>(d: &mut Decoder<'a>) -> Result<Vec<&'a str>> {
    list(d, |d| Ok(d.text()?))
}

fn w_texts(out: &mut Vec<u8>, v: &[&str]) {
    w_list(out, v, |o, t| w_text(o, t));
}

/// A plugin id forms a native symbol: `[a-z][a-z0-9_]{0,62}`.
pub(crate) fn valid_id(s: &str) -> bool {
    let b = s.as_bytes();
    !b.is_empty()
        && b.len() <= 63
        && b[0].is_ascii_lowercase()
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'_')
}

impl<'a> Identification<'a> {
    pub fn decode(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        let mut d = Decoder::new(buf, *limits)?;
        let v = dec_ident(&mut d)?;
        d.finish()?;
        Ok(v)
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        enc_ident(out, self)
    }
}

impl<'a> Manifest<'a> {
    pub fn decode(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        let mut d = Decoder::new(buf, *limits)?;
        let v = Self::read(&mut d)?;
        d.finish()?;
        Ok(v)
    }

    pub fn read(d: &mut Decoder<'a>) -> Result<Self> {
        let h = d.head()?;
        if h.major != 5 {
            return Err(Error::Type);
        }
        if !(11..=13).contains(&h.arg) {
            return Err(Error::Field);
        }
        let mut more = h.arg - 11;
        key(d, "id")?;
        let id = d.text()?;
        if !valid_id(id) {
            return Err(Error::Value);
        }
        key(d, "kind")?;
        let kind = Kind::read(d)?;
        key(d, "roles")?;
        let roles = list1(d, Role::read)?;
        let (mut inputs, mut takes) = (1, Vec::new());
        let mut next = d.text().map_err(|_| Error::Field)?;
        if more > 0 && next == "takes" {
            takes = list1(d, |d| Ok(d.text()?))?;
            more -= 1;
            next = d.text().map_err(|_| Error::Field)?;
        }
        if more > 0 && next == "inputs" {
            inputs = u64_(d)?;
            if inputs < 2 {
                return Err(Error::Value);
            }
            more -= 1;
            next = d.text().map_err(|_| Error::Field)?;
        }
        if more > 0 || next != "version" {
            return Err(Error::Field);
        }
        let version = d.text()?;
        key(d, "profiles")?;
        let profiles = list(d, dec_profile)?;
        key(d, "abi-version")?;
        let abi_version = u64_(d)?;
        if abi_version != 1 {
            return Err(Error::Value);
        }
        key(d, "architecture")?;
        let architecture = opt_text(d)?;
        key(d, "identification")?;
        let identification = dec_ident(d)?;
        key(d, "unipath-drivers")?;
        let unipath_drivers = texts(d)?;
        key(d, "value-layout-cddl")?;
        let value_layout_cddl = opt_text(d)?;
        key(d, "runtime-requirements")?;
        let runtime_requirements = texts(d)?;
        Ok(Manifest {
            id,
            version,
            kind,
            abi_version,
            architecture,
            roles,
            identification,
            profiles,
            unipath_drivers,
            value_layout_cddl,
            runtime_requirements,
            inputs,
            takes,
        })
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        w_map(out, 11 + usize::from(self.inputs > 1) + usize::from(!self.takes.is_empty()));
        w_key(out, "id");
        w_text(out, self.id);
        w_key(out, "kind");
        w_text(out, self.kind.name());
        w_key(out, "roles");
        w_list(out, &self.roles, |o, r| w_text(o, r.name()));
        if !self.takes.is_empty() {
            w_key(out, "takes");
            w_texts(out, &self.takes);
        }
        if self.inputs > 1 {
            w_key(out, "inputs");
            w_u64(out, self.inputs);
        }
        w_key(out, "version");
        w_text(out, self.version);
        w_key(out, "profiles");
        w_list(out, &self.profiles, enc_profile);
        w_key(out, "abi-version");
        w_u64(out, self.abi_version);
        w_key(out, "architecture");
        w_opt_text(out, &self.architecture);
        w_key(out, "identification");
        enc_ident(out, &self.identification);
        w_key(out, "unipath-drivers");
        w_texts(out, &self.unipath_drivers);
        w_key(out, "value-layout-cddl");
        w_opt_text(out, &self.value_layout_cddl);
        w_key(out, "runtime-requirements");
        w_texts(out, &self.runtime_requirements);
    }
}

fn dec_profile<'a>(d: &mut Decoder<'a>) -> Result<Profile<'a>> {
    map(d, 4)?;
    key(d, "name")?;
    let name = d.text()?;
    key(d, "fixed")?;
    let fixed = value(d)?;
    key(d, "bundle-file")?;
    let bundle_file = opt_text(d)?;
    key(d, "identification")?;
    Ok(Profile { name, fixed, bundle_file, identification: dec_ident(d)? })
}

fn enc_profile(out: &mut Vec<u8>, p: &Profile) {
    w_map(out, 4);
    w_key(out, "name");
    w_text(out, p.name);
    w_key(out, "fixed");
    w_value(out, &p.fixed);
    w_key(out, "bundle-file");
    w_opt_text(out, &p.bundle_file);
    w_key(out, "identification");
    enc_ident(out, &p.identification);
}

fn dec_ident<'a>(d: &mut Decoder<'a>) -> Result<Identification<'a>> {
    let mut k = Keys::open(d, 7, 11)?;
    let mime = if k.has(d, "mime")? { Some(dec_mime(d)?) } else { None };
    k.need(d, "rank")?;
    let rank = Rank::read(d)?;
    let tags = if k.has(d, "tags")? { Some(dec_tags(d)?) } else { None };
    let judge = if k.has(d, "judge")? { Some(Judge::read(d)?) } else { None };
    k.need(d, "magic")?;
    let magic = list(d, |d| {
        arr(d, 2)?;
        Ok((u64_(d)?, d.bytes()?))
    })?;
    k.need(d, "claims")?;
    let claims = list(d, dec_claim)?;
    let aliases = if k.has(d, "aliases")? { list1(d, |d| Ok(d.text()?))? } else { Vec::new() };
    k.need(d, "container")?;
    let container = if null(d)? {
        None
    } else {
        map(d, 2)?;
        key(d, "enumerates")?;
        let enumerates = bool_(d)?;
        key(d, "random-access")?;
        Some(Container { enumerates, random_access: bool_(d)? })
    };
    k.need(d, "extensions")?;
    let extensions = texts(d)?;
    k.need(d, "supersedes")?;
    let supersedes = texts(d)?;
    k.need(d, "load-policy")?;
    let (name, n) = variant(d)?;
    let load_policy = match name {
        "identify" => want(0, n).map(|_| LoadPolicy::Identify)?,
        "lazy" => want(0, n).map(|_| LoadPolicy::Lazy)?,
        "full" => want(0, n).map(|_| LoadPolicy::Full)?,
        "depth" => {
            want(1, n)?;
            LoadPolicy::Depth(u64_(d)?)
        }
        _ => return Err(Error::Variant),
    };
    k.end()?;
    Ok(Identification { extensions, magic, rank, supersedes, load_policy, claims, container, tags, judge, aliases, mime })
}

fn enc_ident(out: &mut Vec<u8>, i: &Identification) {
    let more = [i.mime.is_some(), i.tags.is_some(), i.judge.is_some(), !i.aliases.is_empty()].iter().filter(|m| **m).count();
    w_map(out, 7 + more);
    if let Some(m) = i.mime {
        w_key(out, "mime");
        w_text(out, m);
    }
    w_key(out, "rank");
    w_text(out, i.rank.name());
    if let Some(t) = &i.tags {
        w_key(out, "tags");
        w_list(out, t, enc_tag);
    }
    if let Some(j) = i.judge {
        w_key(out, "judge");
        w_text(out, j.name());
    }
    w_key(out, "magic");
    w_list(out, &i.magic, |o, (off, b)| {
        w_arr(o, 2);
        w_u64(o, *off);
        w_bytes(o, b);
    });
    w_key(out, "claims");
    w_list(out, &i.claims, enc_claim);
    if !i.aliases.is_empty() {
        w_key(out, "aliases");
        w_texts(out, &i.aliases);
    }
    w_key(out, "container");
    w_opt(out, &i.container, |o, c| {
        w_map(o, 2);
        w_key(o, "enumerates");
        w_bool(o, c.enumerates);
        w_key(o, "random-access");
        w_bool(o, c.random_access);
    });
    w_key(out, "extensions");
    w_texts(out, &i.extensions);
    w_key(out, "supersedes");
    w_texts(out, &i.supersedes);
    w_key(out, "load-policy");
    match i.load_policy {
        LoadPolicy::Identify => w_variant(out, "identify", 0),
        LoadPolicy::Lazy => w_variant(out, "lazy", 0),
        LoadPolicy::Full => w_variant(out, "full", 0),
        LoadPolicy::Depth(n) => {
            w_variant(out, "depth", 1);
            w_u64(out, n);
        }
    }
}

fn dec_claim<'a>(d: &mut Decoder<'a>) -> Result<Claim<'a>> {
    let h = d.head()?;
    if h.major != 5 {
        return Err(Error::Type);
    }
    // Of those that can be left out, `tree`, `by-id` and `parts` come first, and `by-name` behind `anchor`.
    let mut left = h.arg.checked_sub(3).filter(|n| *n <= 4).ok_or(Error::Field)?;
    let mut next = d.text()?;
    let mut tree = None;
    if next == "tree" {
        tree = Some(d.text()?);
        left = left.checked_sub(1).ok_or(Error::Field)?;
        next = d.text()?;
    }
    let mut by_id = None;
    if next == "by-id" {
        map(d, 4)?;
        key(d, "id")?;
        let id = d.text()?;
        key(d, "age")?;
        let age = opt_text(d)?;
        key(d, "group")?;
        let group = d.text()?;
        key(d, "needs")?;
        by_id = Some(ById { id, age, group, needs: d.text()? });
        left = left.checked_sub(1).ok_or(Error::Field)?;
        next = d.text()?;
    }
    let mut parts = None;
    if next == "parts" {
            map(d, 4)?;
            key(d, "name")?;
            let name = d.text()?;
            key(d, "count")?;
            let count = d.text()?;
            key(d, "first")?;
            let first = u64_(d)?;
            key(d, "number")?;
            parts = Some(Parts { name, number: d.text()?, first, count });
        left = left.checked_sub(1).ok_or(Error::Field)?;
        next = d.text()?;
    }
    if next != "anchor" {
        return Err(Error::Field);
    }
    let anchor = d.text()?;
    let by_name = left == 1;
    if by_name {
        key(d, "by-name")?;
        if !bool_(d)? {
            return Err(Error::Field);
        }
    } else if left > 0 {
        return Err(Error::Field);
    }
    key(d, "members")?;
    let members = list(d, |d| {
        arr(d, 2)?;
        Ok((d.text()?, d.text()?))
    })?;
    key(d, "required")?;
    Ok(Claim { anchor, members, required: texts(d)?, parts, tree, by_name, by_id })
}

fn enc_claim(out: &mut Vec<u8>, c: &Claim) {
    w_map(out, 3 + usize::from(c.parts.is_some()) + usize::from(c.tree.is_some()) + usize::from(c.by_name) + usize::from(c.by_id.is_some()));
    if let Some(t) = c.tree {
        w_key(out, "tree");
        w_text(out, t);
    }
    if let Some(b) = &c.by_id {
        w_key(out, "by-id");
        w_map(out, 4);
        w_key(out, "id");
        w_text(out, b.id);
        w_key(out, "age");
        w_opt_text(out, &b.age);
        w_key(out, "group");
        w_text(out, b.group);
        w_key(out, "needs");
        w_text(out, b.needs);
    }
    if let Some(p) = &c.parts {
        w_key(out, "parts");
        w_map(out, 4);
        w_key(out, "name");
        w_text(out, p.name);
        w_key(out, "count");
        w_text(out, p.count);
        w_key(out, "first");
        w_u64(out, p.first);
        w_key(out, "number");
        w_text(out, p.number);
    }
    w_key(out, "anchor");
    w_text(out, c.anchor);
    if c.by_name {
        w_key(out, "by-name");
        w_bool(out, true);
    }
    w_key(out, "members");
    w_list(out, &c.members, |o, (r, p)| {
        w_arr(o, 2);
        w_text(o, r);
        w_text(o, p);
    });
    w_key(out, "required");
    w_texts(out, &c.required);
}

names!(BundleFormat, BUNDLE_FORMATS, [Bfbs = "bfbs", FileDescriptorSet = "FileDescriptorSet", Value = "value"]);

/// A profile that a schema bundle adds to its plugin: `file` names one of the bundle's files.
#[derive(Clone, Debug, PartialEq)]
pub struct BundleProfile<'a> {
    pub name: &'a str,
    pub file: &'a str,
    pub identification: Identification<'a>,
}

/// A data file of a schema bundle, next to the bundle file, with its SHA-256.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleFile<'a> {
    pub path: &'a str,
    pub format: BundleFormat,
    pub digest: &'a [u8],
}

/// Fixed-state data (`.bfbs`, descriptor sets, values) with the profiles that use it (cddl/manifest.cddl
/// `schema-bundle`). It names the plugin and plugin version the data is for.
#[derive(Clone, Debug, PartialEq)]
pub struct SchemaBundle<'a> {
    pub id: &'a str,
    pub version: &'a str,
    pub plugin: &'a str,
    pub plugin_version: &'a str,
    pub profiles: Vec<BundleProfile<'a>>,
    pub files: Vec<BundleFile<'a>>,
}

impl<'a> SchemaBundle<'a> {
    pub fn decode(buf: &'a [u8], limits: &Limits) -> Result<Self> {
        let mut d = Decoder::new(buf, *limits)?;
        let v = Self::read(&mut d)?;
        d.finish()?;
        Ok(v)
    }

    pub fn read(d: &mut Decoder<'a>) -> Result<Self> {
        map(d, 6)?;
        key(d, "id")?;
        let id = d.text()?;
        key(d, "files")?;
        let files = list1(d, |d| {
            map(d, 3)?;
            key(d, "path")?;
            let path = d.text()?;
            key(d, "digest")?;
            let digest = d.bytes()?;
            if digest.len() != 32 {
                return Err(Error::Value);
            }
            key(d, "format")?;
            Ok(BundleFile { path, digest, format: BundleFormat::read(d)? })
        })?;
        key(d, "plugin")?;
        let plugin = d.text()?;
        if !valid_id(plugin) {
            return Err(Error::Value);
        }
        key(d, "version")?;
        let version = d.text()?;
        key(d, "profiles")?;
        let profiles = list1(d, |d| {
            map(d, 3)?;
            key(d, "file")?;
            let file = d.text()?;
            key(d, "name")?;
            let name = d.text()?;
            key(d, "identification")?;
            Ok(BundleProfile { name, file, identification: dec_ident(d)? })
        })?;
        key(d, "plugin-version")?;
        let plugin_version = d.text()?;
        Ok(SchemaBundle { id, version, plugin, plugin_version, profiles, files })
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        w_map(out, 6);
        w_key(out, "id");
        w_text(out, self.id);
        w_key(out, "files");
        w_list(out, &self.files, |o, f| {
            w_map(o, 3);
            w_key(o, "path");
            w_text(o, f.path);
            w_key(o, "digest");
            w_bytes(o, f.digest);
            w_key(o, "format");
            w_text(o, f.format.name());
        });
        w_key(out, "plugin");
        w_text(out, self.plugin);
        w_key(out, "version");
        w_text(out, self.version);
        w_key(out, "profiles");
        w_list(out, &self.profiles, |o, p| {
            w_map(o, 3);
            w_key(o, "file");
            w_text(o, p.file);
            w_key(o, "name");
            w_text(o, p.name);
            w_key(o, "identification");
            enc_ident(o, &p.identification);
        });
        w_key(out, "plugin-version");
        w_text(out, self.plugin_version);
    }
}
