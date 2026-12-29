//! Plugin discovery from directories (plan 8.6).
//!
//! A directory is scanned for four kinds of file:
//!
//! | file | what it is |
//! |---|---|
//! | `*.so`, on Windows `*.dll`, on macOS `*.dylib` | a native plugin; its id is read from the `pparse_plugin_v1_<id>` symbol |
//! | `*.wasm` | a WASM plugin (needs the `wasm-wasmi` feature) |
//! | `*.pparse-rpc` | an RPC plugin descriptor: `exec <program>`, `arg <text>` lines, `env KEY=VALUE` lines, `#` comments; a relative program containing `/` is relative to the descriptor |
//! | `*.pparse-bundle` | a schema bundle: a CBOR `schema-bundle` whose files sit next to it |
//!
//! The manifest comes from the plugin itself, and is cached by the SHA-256 of the file (for an
//! RPC descriptor: of the descriptor plus the program file, when the program is a file), so a
//! rescan loads only files that are new or changed. The cache can also live in a directory,
//! shared between runs. Bundles are verified on every scan: their data files must be re-hashed to
//! notice a change. Files that cannot be used are reported with a reason, never silently dropped.
//!
//! **Embedded files** (`Discovery::add_embedded`) are files held in memory, usually built into the
//! host binary: WASM plugins, schema bundles and the data files of bundles, by a relative name.
//! They are found like the files of a directory, after the directories, so a plugin in a given
//! directory takes the place of an embedded one with the same id (the embedded one is then listed
//! as skipped). Native and RPC plugins cannot be embedded.
//!
//! **Remote sources** (`Discovery::add_remote`, remote.rs) are stores on a web server, mirrored into a cache folder by hash on each
//! scan and then searched like a directory. From a source that is not trusted, native and RPC plugins are refused.
//!
//! **Signatures** (`Discovery::trust_keys`, `require_signatures`; signature.rs, the feature `plugin-signatures`): a file of a source with
//! trusted keys whose signature is not good is refused before anything of it is loaded, and one without a signature if they are
//! required. The files of a bundle are covered by the digests in it, and the program of an RPC plugin, if the descriptor gives a path to
//! it, needs a signature of its own. A remote source with keys can be used from its cache when its index cannot be had; every file then
//! needs a good signature. Signatures do not make a source trusted. Embedded and linked plugins are part of the host.

use crate::RpcCommand;
#[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
use crate::{NativeLibrary, NativePlugins};
use crate::RpcPlugins;
use crate::object::{NATIVE, OWN};
use pparse_cbor::{Limits, Value, encode_value};
use pparse_core::{Context, Plugins, Scanner};
use pparse_digest::sha256;
use pparse_msg::{Identification, Kind, Manifest, Role, SchemaBundle};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

/// How deep directories are searched.
const MAX_DEPTH: usize = 8;

/// Where a discovered plugin runs from.
#[derive(Clone, Debug)]
pub enum PluginSource {
    Native { path: PathBuf },
    Wasm { path: PathBuf },
    /// A WASM plugin held in memory, by the name it was embedded under.
    Embedded { name: String, bytes: &'static [u8] },
    /// A native plugin linked into the host (plan 8.8; the `static-plugins` feature).
    #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
    Static { lib: crate::NativeLibrary },
    Rpc { descriptor: PathBuf, command: RpcCommand },
}

/// A source of plugins, in the order in which those of its kind were added.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SourceId {
    /// Every source without keys of its own.
    Any,
    Directory(usize),
    Remote(usize),
}

/// A discovered plugin: its manifest (as the plugin reported it) and where it came from.
#[derive(Clone, Debug)]
pub struct PluginInfo {
    pub id: String,
    pub version: String,
    pub kind: Kind,
    /// SHA-256 of the file the manifest is cached under.
    pub hash: [u8; 32],
    pub source: PluginSource,
    manifest: Vec<u8>,
}

impl PluginInfo {
    /// The manifest message bytes.
    pub fn manifest_bytes(&self) -> &[u8] {
        &self.manifest
    }

    pub fn manifest(&self) -> Manifest<'_> {
        Manifest::decode(&self.manifest, &Limits::DEFAULT).expect("validated at discovery")
    }
}

/// Where a profile was declared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileSource {
    /// In the plugin's own manifest.
    Manifest,
    /// In the schema bundle with this id.
    Bundle(String),
}

/// A named fixed state of a plugin, usable as a `child` parser.
#[derive(Clone, Debug)]
pub struct ProfileInfo {
    pub name: String,
    pub plugin: String,
    pub source: ProfileSource,
    /// The fixed state as canonical CBOR, when a manifest profile carries it inline.
    pub fixed: Option<Vec<u8>>,
    /// A manifest profile's named bundle file, unresolved.
    pub bundle_file: Option<String>,
    /// A bundle profile's data file: verified against the bundle's digest.
    pub data_file: Option<PathBuf>,
    /// The same for a bundle that was embedded: the data itself.
    pub data_embedded: Option<&'static [u8]>,
}

impl ProfileInfo {
    /// The bundle data of the profile, from its file or from memory.
    pub fn data(&self) -> Option<Vec<u8>> {
        match (&self.data_file, self.data_embedded) {
            (_, Some(b)) => Some(b.to_vec()),
            (Some(p), None) => std::fs::read(p).ok(),
            (None, None) => None,
        }
    }
}

/// A schema bundle that was found and verified.
#[derive(Clone, Debug)]
pub struct BundleInfo {
    pub id: String,
    pub plugin: String,
    pub path: PathBuf,
    bytes: Vec<u8>,
}

impl BundleInfo {
    pub fn bundle(&self) -> SchemaBundle<'_> {
        SchemaBundle::decode(&self.bytes, &Limits::DEFAULT).expect("validated at discovery")
    }
}

/// A file discovery could not use, and why.
#[derive(Clone, Debug)]
pub struct Skipped {
    pub path: PathBuf,
    pub reason: String,
}

/// What a scan loaded and what the cache answered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiscoveryStats {
    /// Plugins that were started or loaded to ask for their manifest.
    pub loads: usize,
    /// Manifests answered from the cache by file hash.
    pub cache_hits: usize,
}

/// Everything one scan found.
#[derive(Clone, Debug, Default)]
pub struct Registry {
    plugins: BTreeMap<String, PluginInfo>,
    profiles: BTreeMap<String, ProfileInfo>,
    bundles: Vec<BundleInfo>,
    skipped: Vec<Skipped>,
    /// The names of plugins and profiles, and their aliases.
    names: BTreeSet<String>,
    /// Programs that are sources, by their schemes.
    programs: BTreeMap<String, PathBuf>,
}

/// The scheme of a program that is a source (spec/source.md): `pparse-source-SCHEME`.
pub(crate) fn source_scheme(name: &str) -> Option<&str> {
    let s = name.strip_prefix("pparse-source-")?;
    let s = if cfg!(windows) { s.strip_suffix(".exe")? } else { s };
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'+' || b == b'-')).then_some(s)
}

impl Registry {
    /// Programs that are sources, by their schemes. Nothing has started them.
    pub fn sources(&self) -> &BTreeMap<String, PathBuf> {
        &self.programs
    }


    /// Reserve the names of these entries. If one is taken, none is, and it comes back as the name of its entry and the name that is taken.
    fn take<'a>(&mut self, entries: &[(&'a str, &Identification<'a>)]) -> Result<(), (&'a str, &'a str)> {
        let mut new = BTreeSet::new();
        for (name, i) in entries {
            for n in std::iter::once(name).chain(&i.aliases) {
                if self.names.contains(*n) || !new.insert(n.to_string()) {
                    return Err((*name, *n));
                }
            }
        }
        self.names.append(&mut new);
        Ok(())
    }

    pub fn plugin(&self, id: &str) -> Option<&PluginInfo> {
        self.plugins.get(id)
    }

    pub fn plugins(&self) -> impl Iterator<Item = &PluginInfo> {
        self.plugins.values()
    }

    pub fn profile(&self, name: &str) -> Option<&ProfileInfo> {
        self.profiles.get(name)
    }

    pub fn profiles(&self) -> impl Iterator<Item = &ProfileInfo> {
        self.profiles.values()
    }

    pub fn bundles(&self) -> &[BundleInfo] {
        &self.bundles
    }

    pub fn skipped(&self) -> &[Skipped] {
        &self.skipped
    }

    /// The identification table for everything found: each plugin and its manifest profiles, and the
    /// profiles of verified bundles (opened with the bundle file's name as `BundleFile`).
    pub fn scanner(&self) -> Scanner {
        let mut scanner = Scanner::new();
        for p in self.plugins.values() {
            scanner.add_manifest_with(&p.manifest(), |name| self.profiles.get(name).is_some_and(|q| q.plugin == p.id));
        }
        for b in &self.bundles {
            let bundle = b.bundle();
            for p in &bundle.profiles {
                scanner.add_bundle_profile(bundle.plugin, p.name, p.file, &p.identification);
            }
        }
        scanner
    }

    /// The loaders for everything found, as one `Plugins` for the driver. Plugins that now fail
    /// to load (the file changed since the scan, say) are listed with the reason and left out.
    pub fn plugin_set(&self) -> (PluginSet, Vec<(String, String)>) {
        let mut set = PluginSet::default();
        let mut failed = Vec::new();
        for p in self.plugins.values() {
            match &p.source {
                #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
                PluginSource::Native { path } => {
                    if let Err(e) = set.native.add(path, &p.id) {
                        failed.push((p.id.clone(), e.to_string()));
                    }
                }
                #[cfg(not(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64")))]
                PluginSource::Native { .. } => failed.push((p.id.clone(), "native plugins need 64-bit Linux, macOS or Windows".to_string())),
                #[cfg(feature = "wasm-wasmi")]
                PluginSource::Wasm { path } => match crate::WasmModule::from_file(path, &p.id) {
                    Ok(m) => set.wasm.add(m),
                    Err(e) => failed.push((p.id.clone(), e.to_string())),
                },
                #[cfg(not(feature = "wasm-wasmi"))]
                PluginSource::Wasm { .. } => failed.push((p.id.clone(), "built without the wasm-wasmi feature".to_string())),
                #[cfg(feature = "wasm-wasmi")]
                PluginSource::Embedded { bytes, .. } => match crate::WasmModule::from_bytes(bytes, &p.id) {
                    Ok(m) => set.wasm.add(m),
                    Err(e) => failed.push((p.id.clone(), e.to_string())),
                },
                #[cfg(not(feature = "wasm-wasmi"))]
                PluginSource::Embedded { .. } => failed.push((p.id.clone(), "built without the wasm-wasmi feature".to_string())),
                #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
                PluginSource::Static { lib } => set.native.insert(*lib),
                PluginSource::Rpc { command, .. } => set.rpc.register(&p.id, &p.version, command.clone()),
            }
            set.ids.insert(p.id.clone(), p.source.kind());
            let m = p.manifest();
            set.extra.insert(p.id.clone(), (m.inputs, m.takes.iter().map(|t| t.to_string()).collect()));
            if m.roles.contains(&Role::Fields) {
                set.with_fields.insert(p.id.clone());
            }
        }
        let mut scanner = self.scanner();
        scanner.retain_plugins(|id| !failed.iter().any(|(f, _)| f == id));
        set.scanner = Some(Rc::new(scanner));
        set.files = self.profiles.values().filter_map(|p| Some((p.name.clone(), p.data_file.clone()?))).collect();
        set.embedded = self.profiles.values().filter_map(|p| Some((p.name.clone(), p.data_embedded?))).collect();
        (set, failed)
    }
}

impl PluginSource {
    fn kind(&self) -> Kind {
        match self {
            PluginSource::Native { .. } => Kind::Native,
            #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
            PluginSource::Static { .. } => Kind::Native,
            PluginSource::Wasm { .. } | PluginSource::Embedded { .. } => Kind::Wasm,
            PluginSource::Rpc { .. } => Kind::Rpc,
        }
    }
}

/// Native, WASM and RPC plugins behind one `Plugins`, by plugin id.
#[derive(Default)]
pub struct PluginSet {
    ids: BTreeMap<String, Kind>,
    /// Of their manifests: `inputs` and `takes`.
    extra: BTreeMap<String, (u64, Vec<String>)>,
    /// Those with the role `fields`.
    with_fields: BTreeSet<String>,
    #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
    native: NativePlugins,
    #[cfg(feature = "wasm-wasmi")]
    wasm: crate::WasmPlugins,
    rpc: RpcPlugins,
    scanner: Option<Rc<Scanner>>,
    /// The bundle file of each profile that has one.
    files: BTreeMap<String, PathBuf>,
    /// The bundle data of each profile of an embedded bundle.
    embedded: BTreeMap<String, &'static [u8]>,
}

impl Plugins for PluginSet {
    fn version(&self, parser: &str) -> Option<String> {
        match self.ids.get(parser)? {
            #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
            Kind::Native => self.native.version(parser),
            #[cfg(feature = "wasm-wasmi")]
            Kind::Wasm => self.wasm.version(parser),
            Kind::Rpc => self.rpc.version(parser),
            _ => None,
        }
    }

    fn context(&mut self, parser: &str) -> Option<Box<dyn Context>> {
        match self.ids.get(parser)? {
            #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
            Kind::Native => self.native.context(parser),
            #[cfg(feature = "wasm-wasmi")]
            Kind::Wasm => self.wasm.context(parser),
            Kind::Rpc => self.rpc.context(parser),
            _ => None,
        }
    }

    fn scanner(&self) -> Option<Rc<Scanner>> {
        self.scanner.clone()
    }

    fn inputs(&self, codec: &str) -> u64 {
        self.extra.get(codec).map_or(1, |e| e.0)
    }

    fn takes(&self, parser: &str) -> Vec<String> {
        self.extra.get(parser).map(|e| e.1.clone()).unwrap_or_default()
    }

    fn fields(&self, parser: &str) -> bool {
        self.with_fields.contains(parser)
    }

    fn bundle_file(&self, profile: &str) -> Option<Vec<u8>> {
        if let Some(b) = self.embedded.get(profile) {
            return Some(b.to_vec());
        }
        std::fs::read(self.files.get(profile)?).ok()
    }
}

/// Scans directories for plugins and keeps the manifest cache between scans.
pub struct Discovery {
    roots: Vec<PathBuf>,
    beside: Option<PathBuf>,
    remotes: Vec<crate::RemoteSource>,
    #[cfg_attr(not(feature = "static-plugins"), allow(dead_code))]
    statics: bool,
    embedded: Vec<(String, &'static [u8])>,
    cache_dir: Option<PathBuf>,
    rpc_timeout: Duration,
    cache: BTreeMap<String, Vec<u8>>,
    stats: DiscoveryStats,
    #[cfg(feature = "plugin-signatures")]
    keys: BTreeMap<SourceId, PathBuf>,
    #[cfg(feature = "plugin-signatures")]
    signed: bool,
    #[cfg(feature = "plugin-signatures")]
    verifier: crate::signature::Verifier,
}

impl Default for Discovery {
    fn default() -> Self {
        Discovery {
            roots: Vec::new(),
            beside: None,
            remotes: Vec::new(),
            statics: false,
            embedded: Vec::new(),
            cache_dir: None,
            rpc_timeout: Duration::from_secs(60),
            cache: BTreeMap::new(),
            stats: DiscoveryStats::default(),
            #[cfg(feature = "plugin-signatures")]
            keys: BTreeMap::new(),
            #[cfg(feature = "plugin-signatures")]
            signed: false,
            #[cfg(feature = "plugin-signatures")]
            verifier: Default::default(),
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

impl Discovery {
    pub fn new() -> Self {
        Self::default()
    }

    /// Search this directory (recursively) on every scan.
    pub fn add_directory(&mut self, dir: impl Into<PathBuf>) -> &mut Self {
        self.roots.push(dir.into());
        self
    }

    /// Search the folder of the program for plugins with the names that a build gives them, but not what is below it, and without
    /// those for tests and examples. After the directories.
    pub fn add_beside(&mut self, dir: impl Into<PathBuf>) -> &mut Self {
        self.beside = Some(dir.into());
        self
    }

    /// A store on a web server (an S3 bucket with public objects, or any static server) with `pparse-index.txt` at its root: its files
    /// are fetched into `cache` (by hash, only when they changed) on every scan. Unless `trusted`, only its WASM plugins and bundles
    /// are used.
    pub fn add_remote(&mut self, url: &str, trusted: bool, cache: impl AsRef<Path>) -> &mut Self {
        self.remotes.push(crate::RemoteSource::new(url, trusted, cache.as_ref()));
        self
    }

    /// The keys that may sign the plugins of a source: a file of `allowed_signers`, as for ssh-keygen(1).
    #[cfg(feature = "plugin-signatures")]
    pub fn trust_keys(&mut self, source: SourceId, file: impl Into<PathBuf>) -> &mut Self {
        self.keys.insert(source, file.into());
        self
    }

    /// Refuse plugin files without a signature. Otherwise only a signature that is not good is a reason to refuse one.
    #[cfg(feature = "plugin-signatures")]
    pub fn require_signatures(&mut self) -> &mut Self {
        self.signed = true;
        self
    }

    #[cfg(feature = "plugin-signatures")]
    fn keys_of(&self, source: SourceId) -> Option<PathBuf> {
        self.keys.get(&source).or_else(|| self.keys.get(&SourceId::Any)).cloned()
    }

    #[cfg(not(feature = "plugin-signatures"))]
    fn keys_of(&self, _source: SourceId) -> Option<PathBuf> {
        None
    }

    /// Whether the signature of a file allows its use; `cached`: it is only known from the cache of its source.
    #[cfg(feature = "plugin-signatures")]
    fn verify(&mut self, path: &Path, source: SourceId, cached: bool) -> Result<(), String> {
        let name = path.to_str().unwrap_or("");
        let is_source = path.file_name().and_then(|n| n.to_str()).and_then(source_scheme).is_some();
        if !is_source && !NATIVE.iter().chain(&[".wasm", ".pparse-rpc", ".pparse-bundle"]).any(|e| name.ends_with(e)) {
            return Ok(());
        }
        let (keys, required) = (self.keys_of(source), self.signed || cached);
        if keys.is_none() && !required {
            return Ok(());
        }
        let read = |p: &Path| std::fs::read(p).map_err(|e| format!("cannot read: {e}"));
        let bytes = read(path)?;
        self.verifier.check(path, &bytes, keys.as_deref(), required)?;
        if name.ends_with(".pparse-rpc") {
            let text = std::str::from_utf8(&bytes).map_err(|_| "descriptor is not UTF-8")?;
            let program = PathBuf::from(parse_descriptor(text, path.parent().unwrap_or(Path::new(".")))?.program);
            if program.components().count() > 1 {
                let bytes = read(&program).map_err(|e| format!("its program: {e}"))?;
                self.verifier.check(&program, &bytes, keys.as_deref(), required).map_err(|e| format!("its program: {e}"))?;
            }
        }
        Ok(())
    }

    #[cfg(not(feature = "plugin-signatures"))]
    fn verify(&mut self, _path: &Path, _source: SourceId, _cached: bool) -> Result<(), String> {
        Ok(())
    }

    /// Files held in memory, by relative name (`json.wasm`, `bundles/onnx.pparse-bundle`,
    /// `bundles/onnx.desc`): found on every scan, after the directories.
    /// The plugins linked into the host (`crate::static_plugins`): found on every scan after the directories and before
    /// embedded files, so a directory still takes the place of a linked-in plugin with the same id.
    #[cfg(feature = "static-plugins")]
    pub fn add_static(&mut self) -> &mut Self {
        self.statics = true;
        self
    }

    pub fn add_embedded(&mut self, files: &[(&str, &'static [u8])]) -> &mut Self {
        self.embedded.extend(files.iter().map(|(n, b)| (n.to_string(), *b)));
        self
    }

    /// Also keep the manifest cache as files in `dir`, so it survives the process.
    pub fn with_cache_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cache_dir = Some(dir.into());
        self
    }

    /// How long an RPC plugin may take to send its manifest.
    pub fn with_rpc_timeout(mut self, t: Duration) -> Self {
        self.rpc_timeout = t;
        self
    }

    /// What the last scan loaded and what the cache answered.
    pub fn stats(&self) -> DiscoveryStats {
        self.stats
    }

    /// Scan all directories now. Files added since the last scan are found; a file whose bytes
    /// changed has a new hash, so its cache entry is not used.
    pub fn scan(&mut self) -> Registry {
        self.stats = DiscoveryStats::default();
        let mut reg = Registry::default();
        // The files of each source, and whether the source could not be asked.
        let mut sources = Vec::new();
        for (i, root) in self.roots.iter().enumerate() {
            let mut files = Vec::new();
            walk(root, 0, &mut files, &mut reg.skipped);
            sources.push((SourceId::Directory(i), false, files));
        }
        if let Some(dir) = &self.beside {
            sources.push((SourceId::Directory(self.roots.len()), false, plugins_beside(dir)));
        }
        for (i, remote) in self.remotes.iter().enumerate() {
            let mut files = Vec::new();
            let mut cached = false;
            match remote.sync() {
                Ok(problems) => {
                    reg.skipped.extend(problems.into_iter().map(|(path, reason)| Skipped { path, reason }));
                    walk(&remote.mirror, 0, &mut files, &mut reg.skipped);
                }
                Err(reason) => {
                    cached = self.keys_of(SourceId::Remote(i)).is_some() && remote.mirror.is_dir();
                    let reason = if cached { format!("{reason}; what the cache has of it is used if its signature is good") } else { reason };
                    reg.skipped.push(Skipped { path: PathBuf::from(&remote.url), reason });
                    if cached {
                        walk(&remote.mirror, 0, &mut files, &mut reg.skipped);
                    }
                }
            }
            sources.push((SourceId::Remote(i), cached, files));
        }
        let remotes = self.remotes.clone();
        let (mut files, mut refused) = (Vec::new(), std::collections::BTreeSet::new());
        for (source, cached, mut found) in sources {
            found.sort();
            for path in found {
                match remotes.iter().find_map(|r| r.refuses(&path)).map_or_else(|| self.verify(&path, source, cached), Err) {
                    Ok(()) => files.push(path),
                    Err(reason) => {
                        reg.skipped.push(Skipped { path: path.clone(), reason });
                        refused.insert(path);
                    }
                }
            }
        }
        // A file that one source refuses is not used from another.
        files.retain(|path| !refused.contains(path));
        files.sort();
        files.dedup();

        let mut bundles = Vec::new();
        for path in files {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if let Some(scheme) = source_scheme(name) {
                let scheme = scheme.to_string();
                reg.programs.entry(scheme).or_insert(path);
                continue;
            }
            let found = if name.ends_with(OWN) {
                self.native(&path)
            } else if NATIVE.iter().any(|e| name.ends_with(e)) {
                Err("a native plugin for another system".to_string())
            } else if name.ends_with(".wasm") {
                self.wasm(&path)
            } else if name.ends_with(".pparse-rpc") {
                self.rpc(&path)
            } else if name.ends_with(".pparse-bundle") {
                bundles.push(path);
                continue;
            } else {
                continue;
            };
            match found {
                Ok(list) => {
                    for info in list {
                        add_plugin(&mut reg, &path, info);
                    }
                }
                Err(reason) => reg.skipped.push(Skipped { path, reason }),
            }
        }
        #[cfg(feature = "static-plugins")]
        if self.statics {
            let (libs, failed) = crate::native::static_plugins();
            for lib in libs {
                let manifest = match Manifest::decode(lib.manifest_bytes(), &Limits::DEFAULT) {
                    Ok(_) => lib.manifest_bytes().to_vec(),
                    Err(_) => continue,
                };
                let path = PathBuf::from(format!("static:{}", lib.id()));
                add_plugin(&mut reg, &path, Found { hash: sha256(&manifest), manifest, source: PluginSource::Static { lib } });
            }
            reg.skipped.extend(failed.into_iter().map(|reason| Skipped { path: PathBuf::from("static:"), reason }));
        }
        let mut embedded = self.embedded.clone();
        embedded.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, bytes) in &embedded {
            if name.ends_with(".wasm") {
                let path = PathBuf::from(format!("embedded:{name}"));
                match self.embedded_wasm(name, bytes) {
                    Ok(f) => add_plugin(&mut reg, &path, f),
                    Err(reason) => reg.skipped.push(Skipped { path, reason }),
                }
            }
        }
        for path in bundles {
            if let Err(reason) = add_bundle(&mut reg, &path) {
                reg.skipped.push(Skipped { path, reason });
            }
        }
        for (name, bytes) in &embedded {
            if name.ends_with(".pparse-bundle") {
                if let Err(reason) = add_embedded_bundle(&mut reg, name, bytes, &embedded) {
                    reg.skipped.push(Skipped { path: PathBuf::from(format!("embedded:{name}")), reason });
                }
            }
        }
        reg
    }

    #[cfg(feature = "wasm-wasmi")]
    fn embedded_wasm(&mut self, name: &str, bytes: &'static [u8]) -> Result<Found, String> {
        let hash = sha256(bytes);
        let manifest = self.manifest(&hex(&hash), None, || {
            let m = crate::WasmModule::open(bytes).map_err(|e| e.to_string())?;
            Ok(m.manifest_bytes().to_vec())
        })?;
        Ok(Found { hash, manifest, source: PluginSource::Embedded { name: name.to_string(), bytes } })
    }

    #[cfg(not(feature = "wasm-wasmi"))]
    fn embedded_wasm(&mut self, _name: &str, _bytes: &'static [u8]) -> Result<Found, String> {
        Err("built without the wasm-wasmi feature".to_string())
    }

    /// A manifest from the memory cache, the cache directory, or `load`.
    fn manifest(&mut self, key: &str, id: Option<&str>, load: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
        let acceptable = |bytes: &[u8]| match Manifest::decode(bytes, &Limits::DEFAULT) {
            Ok(m) => id.is_none_or(|i| m.id == i),
            Err(_) => false,
        };
        if let Some(b) = self.cache.get(key) {
            if acceptable(b) {
                self.stats.cache_hits += 1;
                return Ok(b.clone());
            }
        }
        if let Some(dir) = &self.cache_dir {
            if let Ok(b) = std::fs::read(dir.join(format!("{key}.manifest"))) {
                if acceptable(&b) {
                    self.stats.cache_hits += 1;
                    self.cache.insert(key.to_string(), b.clone());
                    return Ok(b);
                }
            }
        }
        self.stats.loads += 1;
        let bytes = load()?;
        if !acceptable(&bytes) {
            return Err("the plugin sent a manifest that does not decode".to_string());
        }
        if let Some(dir) = &self.cache_dir {
            let tmp = dir.join(format!("{key}.tmp{}", std::process::id()));
            if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&tmp, &bytes).is_ok() {
                let _ = std::fs::rename(&tmp, dir.join(format!("{key}.manifest")));
            }
        }
        self.cache.insert(key.to_string(), bytes.clone());
        Ok(bytes)
    }

    #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
    fn native(&mut self, path: &Path) -> Result<Vec<Found>, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read: {e}"))?;
        let hash = sha256(&bytes);
        let ids = plugin_ids(&bytes)?;
        if ids.is_empty() {
            return Err("exports no pparse_plugin_v1_<id> symbol".to_string());
        }
        let mut out = Vec::new();
        for id in ids {
            let key = format!("{}-{id}", hex(&hash));
            let manifest = self.manifest(&key, Some(&id), || {
                let lib = NativeLibrary::open(path, &id).map_err(|e| e.to_string())?;
                Ok(lib.manifest_bytes().to_vec())
            })?;
            out.push(Found { hash, manifest, source: PluginSource::Native { path: path.to_path_buf() } });
        }
        Ok(out)
    }

    #[cfg(not(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64")))]
    fn native(&mut self, _path: &Path) -> Result<Vec<Found>, String> {
        Err("native plugins need 64-bit Linux, macOS or Windows".to_string())
    }

    #[cfg(feature = "wasm-wasmi")]
    fn wasm(&mut self, path: &Path) -> Result<Vec<Found>, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read: {e}"))?;
        let hash = sha256(&bytes);
        let manifest = self.manifest(&hex(&hash), None, || {
            let m = crate::WasmModule::open(&bytes).map_err(|e| e.to_string())?;
            Ok(m.manifest_bytes().to_vec())
        })?;
        Ok(vec![Found { hash, manifest, source: PluginSource::Wasm { path: path.to_path_buf() } }])
    }

    #[cfg(not(feature = "wasm-wasmi"))]
    fn wasm(&mut self, _path: &Path) -> Result<Vec<Found>, String> {
        Err("built without the wasm-wasmi feature".to_string())
    }

    fn rpc(&mut self, path: &Path) -> Result<Vec<Found>, String> {
        let text = std::fs::read(path).map_err(|e| format!("cannot read: {e}"))?;
        let dir = path.parent().unwrap_or(Path::new("."));
        let command = parse_descriptor(std::str::from_utf8(&text).map_err(|_| "descriptor is not UTF-8")?, dir)?;
        // The program's bytes count when it is a file: a new build of the plugin is a new entry.
        let mut keyed = text.clone();
        if let Ok(program) = std::fs::read(&command.program) {
            keyed.extend_from_slice(&program);
        }
        let hash = sha256(&keyed);
        let timeout = self.rpc_timeout;
        let manifest = self.manifest(&hex(&hash), None, || {
            RpcPlugins::new().with_timeout(timeout).read_manifest(&command).map_err(|e| e.to_string())
        })?;
        Ok(vec![Found { hash, manifest, source: PluginSource::Rpc { descriptor: path.to_path_buf(), command } }])
    }
}

/// The plugins that a library for this system exports, without loading it.
#[cfg(all(target_os = "linux", target_pointer_width = "64"))]
fn plugin_ids(bytes: &[u8]) -> Result<Vec<String>, String> {
    crate::elf::plugin_ids(bytes).ok_or("not an ELF64 shared object with a dynamic symbol table".to_string())
}

#[cfg(all(any(target_os = "macos", windows), target_pointer_width = "64"))]
fn plugin_ids(bytes: &[u8]) -> Result<Vec<String>, String> {
    crate::native::own_plugin_ids(bytes).map_err(|e| e.to_string())
}

struct Found {
    hash: [u8; 32],
    manifest: Vec<u8>,
    source: PluginSource,
}

/// Lines: `exec <program>`, `arg <text>`, `env KEY=VALUE`; `#` starts a comment line.
fn parse_descriptor(text: &str, dir: &Path) -> Result<RpcCommand, String> {
    let mut program: Option<String> = None;
    let (mut args, mut env) = (Vec::new(), Vec::new());
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match word {
            "exec" if program.is_none() && !rest.is_empty() => {
                // A relative path with a slash is the descriptor's neighbour; a bare name is looked up on PATH.
                let p = if rest.contains('/') && Path::new(rest).is_relative() { dir.join(rest).to_string_lossy().into_owned() } else { rest.to_string() };
                program = Some(p);
            }
            "arg" => args.push(rest.to_string()),
            "env" => {
                let (k, v) = rest.split_once('=').ok_or_else(|| format!("line {}: env needs KEY=VALUE", n + 1))?;
                env.push((k.to_string(), v.to_string()));
            }
            _ => return Err(format!("line {}: expected `exec <program>` (once), `arg <text>` or `env KEY=VALUE`", n + 1)),
        }
    }
    let program = program.ok_or("no `exec` line")?;
    Ok(RpcCommand { program, args, env })
}

/// The native plugins right in a folder, by the names that cargo gives them.
pub fn plugins_beside(dir: &Path) -> Vec<PathBuf> {
    let ours = |p: &PathBuf| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let id = name.strip_prefix("lib").unwrap_or(name).strip_prefix("pparse_plugin_").and_then(|n| n.strip_suffix(std::env::consts::DLL_SUFFIX));
        id.is_some_and(|id| id != "conformance" && id != "example")
    };
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(ours).collect()
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, skipped: &mut Vec<Skipped>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(e) => {
            skipped.push(Skipped { path: dir.to_path_buf(), reason: format!("cannot read directory: {e}") });
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // Symlinked directories are not followed (no loops); symlinked files are fine.
        match entry.file_type() {
            Ok(t) if t.is_dir() => {
                if depth < MAX_DEPTH {
                    walk(&path, depth + 1, out, skipped);
                }
            }
            Ok(_) => out.push(path),
            Err(_) => {}
        }
    }
}

fn add_plugin(reg: &mut Registry, path: &Path, f: Found) {
    let m = match Manifest::decode(&f.manifest, &Limits::DEFAULT) {
        Ok(m) => m,
        Err(_) => {
            reg.skipped.push(Skipped { path: path.to_path_buf(), reason: "manifest does not decode".to_string() });
            return;
        }
    };
    if let Some(prev) = reg.plugins.get(m.id) {
        let reason = format!("duplicate plugin id {} (already provided by {})", m.id, source_path(&prev.source).display());
        reg.skipped.push(Skipped { path: path.to_path_buf(), reason });
        return;
    }
    let id = m.id.to_string();
    if let Err((_, name)) = reg.take(&[(m.id, &m.identification)]) {
        reg.skipped.push(Skipped { path: path.to_path_buf(), reason: format!("name {name} of plugin {id} is already taken") });
        return;
    }
    for p in &m.profiles {
        if let Err((_, name)) = reg.take(&[(p.name, &p.identification)]) {
            let reason = if name == p.name { format!("profile {name} of plugin {id} is already defined") } else { format!("name {name} of profile {} of plugin {id} is already taken", p.name) };
            reg.skipped.push(Skipped { path: path.to_path_buf(), reason });
            continue;
        }
        let fixed = match &p.fixed {
            Value::Null => None,
            v => {
                let mut b = Vec::new();
                encode_value(&mut b, v);
                Some(b)
            }
        };
        reg.profiles.insert(
            p.name.to_string(),
            ProfileInfo {
                name: p.name.to_string(),
                plugin: id.clone(),
                source: ProfileSource::Manifest,
                fixed,
                bundle_file: p.bundle_file.map(str::to_string),
                data_file: None,
                data_embedded: None,
            },
        );
    }
    let kind = f.source.kind();
    let info = PluginInfo { id: id.clone(), version: m.version.to_string(), kind, hash: f.hash, source: f.source, manifest: f.manifest.clone() };
    // `kind` is how the file is loaded. A manifest's own `kind` is what the plugin was built as; one
    // crate built both ways reports one value, so the file decides.
    reg.plugins.insert(id, info);
}

fn source_path(s: &PluginSource) -> PathBuf {
    match s {
        PluginSource::Native { path } | PluginSource::Wasm { path } => path.clone(),
        PluginSource::Embedded { name, .. } => PathBuf::from(format!("embedded:{name}")),
        #[cfg(all(any(target_os = "linux", target_os = "macos", windows), target_pointer_width = "64"))]
        PluginSource::Static { lib } => PathBuf::from(format!("static:{}", lib.id())),
        PluginSource::Rpc { descriptor, .. } => descriptor.clone(),
    }
}

/// A bundle held in memory: its files are the embedded files beside it (relative to its name).
fn add_embedded_bundle(reg: &mut Registry, name: &str, bytes: &'static [u8], files: &[(String, &'static [u8])]) -> Result<(), String> {
    let dir = name.rsplit_once('/').map_or("", |(d, _)| d);
    let b = SchemaBundle::decode(bytes, &Limits::DEFAULT).map_err(|_| "not a valid schema bundle".to_string())?;
    let plugin = reg.plugins.get(b.plugin).ok_or_else(|| format!("bundle for unknown plugin {}", b.plugin))?;
    if plugin.version != b.plugin_version {
        return Err(format!("bundle is for {} version {}, found {}", b.plugin, b.plugin_version, plugin.version));
    }
    let mut resolved = BTreeMap::new();
    for f in &b.files {
        let rel = Path::new(f.path);
        if rel.is_absolute() || rel.components().any(|c| matches!(c, Component::ParentDir | Component::Prefix(_))) {
            return Err(format!("file path {} leaves the bundle directory", f.path));
        }
        let full = if dir.is_empty() { f.path.to_string() } else { format!("{dir}/{}", f.path) };
        let data = files.iter().find(|(n, _)| *n == full).map(|(_, d)| *d).ok_or_else(|| format!("bundle file {} is not embedded", f.path))?;
        if sha256(data)[..] != *f.digest {
            return Err(format!("bundle file {} does not match its digest", f.path));
        }
        resolved.insert(f.path, data);
    }
    for p in &b.profiles {
        if !resolved.contains_key(p.file) {
            return Err(format!("profile {} names {}, which the bundle does not list", p.name, p.file));
        }
    }
    take_bundle(reg, &b)?;
    for p in &b.profiles {
        reg.profiles.insert(
            p.name.to_string(),
            ProfileInfo {
                name: p.name.to_string(),
                plugin: b.plugin.to_string(),
                source: ProfileSource::Bundle(b.id.to_string()),
                fixed: None,
                bundle_file: None,
                data_file: None,
                data_embedded: resolved.get(p.file).copied(),
            },
        );
    }
    reg.bundles.push(BundleInfo { id: b.id.to_string(), plugin: b.plugin.to_string(), path: PathBuf::from(format!("embedded:{name}")), bytes: bytes.to_vec() });
    Ok(())
}

fn take_bundle(reg: &mut Registry, b: &SchemaBundle) -> Result<(), String> {
    let names: Vec<_> = b.profiles.iter().map(|p| (p.name, &p.identification)).collect();
    reg.take(&names).map_err(|(of, name)| if of == name { format!("profile {name} is already defined") } else { format!("name {name} of profile {of} is already taken") })
}

fn add_bundle(reg: &mut Registry, path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read: {e}"))?;
    let b = SchemaBundle::decode(&bytes, &Limits::DEFAULT).map_err(|_| "not a valid schema bundle".to_string())?;
    let plugin = reg.plugins.get(b.plugin).ok_or_else(|| format!("bundle for unknown plugin {}", b.plugin))?;
    if plugin.version != b.plugin_version {
        return Err(format!("bundle is for {} version {}, found {}", b.plugin, b.plugin_version, plugin.version));
    }
    let dir = path.parent().unwrap_or(Path::new("."));
    let mut resolved = BTreeMap::new();
    for f in &b.files {
        let rel = Path::new(f.path);
        if rel.is_absolute() || rel.components().any(|c| matches!(c, Component::ParentDir | Component::Prefix(_))) {
            return Err(format!("file path {} leaves the bundle directory", f.path));
        }
        let full = dir.join(rel);
        let data = std::fs::read(&full).map_err(|e| format!("cannot read bundle file {}: {e}", f.path))?;
        if sha256(&data)[..] != *f.digest {
            return Err(format!("bundle file {} does not match its digest", f.path));
        }
        resolved.insert(f.path, full);
    }
    for p in &b.profiles {
        if !resolved.contains_key(p.file) {
            return Err(format!("profile {} names {}, which the bundle does not list", p.name, p.file));
        }
    }
    take_bundle(reg, &b)?;
    for p in &b.profiles {
        reg.profiles.insert(
            p.name.to_string(),
            ProfileInfo {
                name: p.name.to_string(),
                plugin: b.plugin.to_string(),
                source: ProfileSource::Bundle(b.id.to_string()),
                fixed: None,
                bundle_file: None,
                data_file: resolved.get(p.file).cloned(),
                data_embedded: None,
            },
        );
    }
    reg.bundles.push(BundleInfo { id: b.id.to_string(), plugin: b.plugin.to_string(), path: path.to_path_buf(), bytes: bytes.clone() });
    Ok(())
}

/// The names of formats (spec/hunting.md, "What a format is called"). python/tests/test_hunt.py has the same cases.
#[cfg(test)]
mod tests {
    use super::*;
    use pparse_msg::{BundleFile, BundleFormat, BundleProfile, Profile, Role};

    type Names<'a> = &'a [(&'a str, &'a [&'a str])];

    fn ident<'a>(aliases: &[&'a str]) -> Identification<'a> {
        Identification { aliases: aliases.to_vec(), ..Default::default() }
    }

    fn manifest(id: &str, aliases: &[&str], profiles: Names, drivers: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        Manifest {
            id,
            version: "1",
            kind: Kind::Native,
            abi_version: 1,
            architecture: None,
            roles: vec![Role::Parser],
            identification: ident(aliases),
            profiles: profiles.iter().map(|(name, a)| Profile { name, fixed: Value::Null, bundle_file: None, identification: ident(a) }).collect(),
            unipath_drivers: drivers.to_vec(),
            value_layout_cddl: None,
            runtime_requirements: vec![],
            inputs: 1,
            takes: vec![],
        }
        .encode(&mut out);
        out
    }

    fn registry(manifests: &[Vec<u8>]) -> (Registry, Vec<String>) {
        let mut reg = Registry::default();
        for (n, m) in manifests.iter().enumerate() {
            let path = PathBuf::from(format!("{n}.so"));
            add_plugin(&mut reg, &path, Found { hash: [0; 32], manifest: m.clone(), source: PluginSource::Wasm { path: path.clone() } });
        }
        let why = reg.skipped.iter().map(|s| format!("{}: {}", s.path.display(), s.reason)).collect();
        (reg, why)
    }

    fn entries(reg: &Registry) -> Vec<(String, String)> {
        reg.scanner().entries().iter().map(|e| (e.name.clone(), e.plugin.clone())).collect()
    }

    fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
        v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn an_alias_finds_the_entry() {
        let table = registry(&[manifest("one", &["uno"], &[("part", &["teil"])], &["ns+one", "dat+one"])]).0.scanner();
        let name = |e: Option<&pparse_core::Entry>| e.map(|e| e.name.clone()).unwrap_or_default();
        assert_eq!(["one", "uno", "part", "teil", "deux"].map(|n| name(table.entry(n))), ["one", "one", "part", "part", ""]);
        assert_eq!(table.match_for("teil").unwrap().name, "part");
        assert_eq!(["one", "uno", "part", "teil", "deux"].map(|n| name(table.driver("ns", n))), ["one", "one", "part", "part", ""]);
        assert_eq!(["one", "uno", "part", "teil", "deux"].map(|n| name(table.driver("dat", n))), ["one", "one", "", "", ""]);
    }

    #[test]
    fn a_plugin_with_a_name_that_is_taken() {
        let simple = |id, aliases| manifest(id, aliases, &[], &[]);
        let all = [manifest("one", &["uno"], &[("part", &[])], &[]), simple("one", &[]), simple("uno", &[]), simple("part", &[]), simple("two", &["one"]), simple("three", &["drei", "drei"])];
        let (reg, why) = registry(&all);
        assert_eq!(
            why,
            [
                "1.so: duplicate plugin id one (already provided by 0.so)",
                "2.so: name uno of plugin uno is already taken",
                "3.so: name part of plugin part is already taken",
                "4.so: name one of plugin two is already taken",
                "5.so: name drei of plugin three is already taken",
            ]
        );
        assert_eq!(entries(&reg), pairs(&[("one", "one"), ("part", "one")]));
    }

    #[test]
    fn a_profile_with_a_name_that_is_taken() {
        let two: Names = &[("part", &[]), ("teil", &[]), ("rest", &["one"]), ("last", &[]), ("last", &[])];
        let (reg, why) = registry(&[manifest("one", &[], &[("part", &["teil"])], &[]), manifest("two", &[], two, &[])]);
        assert_eq!(
            why,
            [
                "1.so: profile part of plugin two is already defined",
                "1.so: profile teil of plugin two is already defined",
                "1.so: name one of profile rest of plugin two is already taken",
                "1.so: profile last of plugin two is already defined",
            ]
        );
        assert_eq!(entries(&reg), pairs(&[("one", "one"), ("part", "one"), ("two", "two"), ("last", "two")]));
    }

    #[test]
    fn a_bundle_with_a_name_that_is_taken() {
        let digest = sha256(&[1]);
        let cases: [(Names, Option<&str>); 4] = [
            (&[("a", &[]), ("part", &[])], Some("profile part is already defined")),
            (&[("a", &[]), ("b", &["part"])], Some("name part of profile b is already taken")),
            (&[("a", &["b"]), ("b", &[])], Some("profile b is already defined")),
            (&[("a", &["c"]), ("b", &[])], None),
        ];
        for (profiles, want) in cases {
            let (mut reg, _) = registry(&[manifest("one", &[], &[("part", &[])], &[])]);
            let mut bytes = Vec::new();
            SchemaBundle {
                id: "x",
                version: "1",
                plugin: "one",
                plugin_version: "1",
                profiles: profiles.iter().map(|(name, a)| BundleProfile { name, file: "x.cbor", identification: ident(a) }).collect(),
                files: vec![BundleFile { path: "x.cbor", format: BundleFormat::Value, digest: &digest }],
            }
            .encode(&mut bytes);
            let got = add_embedded_bundle(&mut reg, "x.pparse-bundle", bytes.leak(), &[("x.cbor".into(), &[1])]);
            assert_eq!(got.err().as_deref(), want);
            let names: Vec<String> = entries(&reg).into_iter().map(|(n, _)| n).collect();
            assert_eq!(names, if want.is_some() { vec!["one", "part"] } else { vec!["one", "part", "a", "b"] });
        }
    }
}
