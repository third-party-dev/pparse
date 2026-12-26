//! Signatures of plugins (yannt-6wr3; the feature `plugin-signatures`): `<file>.sig` beside a file is an OpenSSH signature of its bytes in
//! the namespace `pparse-plugin`, as `ssh-keygen -Y sign -n pparse-plugin -f KEY FILE` writes it. The keys that are trusted are in a file
//! of `allowed_signers` (ssh-keygen(1)), one for each source of plugins. `ssh-keygen` does the verification; there is no cryptography here.

use pparse_digest::sha256;
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const NAMESPACE: &str = "pparse-plugin";

/// Signatures that were found good, by the digests of the file, the signature and the keys: a rescan does not verify them again. Only in
/// memory, because a record on disk could be forged.
#[derive(Clone, Default)]
pub struct Verifier {
    good: BTreeSet<[[u8; 32]; 3]>,
}

/// Where the signature of a file is.
pub fn beside(path: &Path) -> PathBuf {
    let mut p = path.as_os_str().to_owned();
    p.push(".sig");
    PathBuf::from(p)
}

/// `ssh-keygen -Y …` with this input: what it wrote if it succeeded.
fn keygen(args: &[&OsStr], input: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let gone = |e: std::io::Error| format!("its signature cannot be checked: ssh-keygen cannot be run ({})", e.kind());
    let mut child = Command::new("ssh-keygen").arg("-Y").args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(gone)?;
    if let Some(mut to) = child.stdin.take() {
        // It may end without reading all of it.
        let _ = to.write_all(input);
    }
    let out = child.wait_with_output().map_err(gone)?;
    Ok(out.status.success().then_some(out.stdout))
}

impl Verifier {
    /// Whether these bytes, read from `path`, may be used from a source with these keys; if not, why.
    pub fn check(&mut self, path: &Path, bytes: &[u8], signers: Option<&Path>, required: bool) -> Result<(), String> {
        let Some(signers) = signers else {
            return if required { Err("signatures are required, and no keys are given for its source".to_string()) } else { Ok(()) };
        };
        let sig = beside(path);
        let signature = match std::fs::read(&sig) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !required => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("it has no signature, which is required".to_string()),
            Err(_) => return Err("its signature cannot be read".to_string()),
        };
        let keys = std::fs::read(signers).map_err(|_| format!("the trusted keys {} cannot be read", signers.display()))?;
        let known = [sha256(bytes), sha256(&signature), sha256(&keys)];
        if self.good.contains(&known) {
            return Ok(());
        }
        let (s, f, sig, signers) = (OsStr::new("-s"), OsStr::new("-f"), sig.as_os_str(), signers.as_os_str());
        let found = keygen(&[OsStr::new("find-principals"), s, sig, f, signers], &[])?.unwrap_or_default();
        let found = String::from_utf8_lossy(&found).into_owned();
        let Some(name) = found.lines().next().and_then(|l| l.split(',').map(str::trim).find(|n| !n.is_empty() && !n.starts_with('!'))) else {
            return Err("its signature is not by a key that is trusted for its source".to_string());
        };
        let args = [OsStr::new("verify"), s, sig, f, signers, OsStr::new("-I"), OsStr::new(name), OsStr::new("-n"), OsStr::new(NAMESPACE)];
        if keygen(&args, bytes)?.is_none() {
            return Err("its signature does not fit: the file was changed, or it was signed for something else".to_string());
        }
        self.good.insert(known);
        Ok(())
    }
}
