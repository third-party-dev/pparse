//! The sources of this host (spec/source.md): those that are a part of it, and programs beside its plugins, `pparse-source-SCHEME`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use pparse_platform::memory::{Memory, credentials, scheme, unknown};
use pparse_platform::source::{Process, Source, Times};
use pparse_platform::RpcCommand;

/// Schemes, and the programs for them.
pub type Programs = BTreeMap<String, PathBuf>;

/// The sources that the build put into the binary: scheme, version, and how to begin.
type Inside = (&'static str, &'static str, fn() -> Box<dyn Source>);

pub const INSIDE: &[Inside] = &[
    #[cfg(feature = "source-dump")]
    ("dump", pparse_source_dump::VERSION, || Box::<pparse_source_dump::Dump>::default()),
    #[cfg(all(feature = "source-process", target_os = "linux"))]
    ("process", pparse_source_process::VERSION, || Box::<pparse_source_process::Processes>::default()),
];

/// Whether this host has a source for what a user names. Everything else is a path.
#[cfg(feature = "hunt")]
pub fn known(programs: &Programs, name: &str) -> bool {
    cfg!(feature = "sources") && pparse_core::is_source(name) && (programs.contains_key(scheme(name)) || INSIDE.iter().any(|i| i.0 == scheme(name)))
}

/// A program in a folder takes the place of a source inside, as plugins do.
pub fn open(programs: &Programs, locator: &str) -> Result<Memory, String> {
    let known = credentials(locator)?;
    let source: Box<dyn Source> = if let Some(p) = programs.get(scheme(locator)) {
        let command = RpcCommand { program: p.to_string_lossy().into_owned(), args: Vec::new(), env: Vec::new() };
        Box::new(Process::start(&command, Times::default()).map_err(|e| format!("cannot start {}: {}", p.display(), super::os_error(e)))?)
    } else if let Some(i) = INSIDE.iter().find(|i| i.0 == scheme(locator)) {
        i.2()
    } else {
        return Err(unknown(locator));
    };
    let memory = Memory::open(source, locator, Vec::new(), known)?;
    if memory.leaves() {
        eprintln!("pparse: when this ends, the target stays as the source leaves it: it can be halted");
    }
    Ok(memory)
}
