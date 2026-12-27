//! Remote discovery (plan 8.6, 8.7; yannt-xjyk): plugins and bundles fetched on demand from a store served over HTTP (an S3 bucket
//! with public objects, or any static server), cached by hash.
//!
//! The store has an index at its root, `pparse-index.txt`: one line per file, `<sha256 hex> <size> <path>`, `#` comments. A scan
//! fetches the index, then each listed file that the cache does not hold with that hash, verifies its SHA-256, and writes it into the
//! cache folder of the source (`<cache>/<sha256 of the base URL>/<path>`), so a later scan reads nothing but the index, and a file
//! that changed on the server has a new hash and is fetched again. The mirror is then discovered like a directory.
//!
//! Trust: a source is untrusted unless the user marks it trusted. From an untrusted source only WASM plugins and schema bundles are
//! used: a native library (`.so`, `.dll`, `.dylib`) or an RPC descriptor (which starts a program) is refused with a reason. This host reads `http:` only
//! (no TLS); an `https:` source is reported as such.

use crate::ReadAt;
use crate::http::Http;
use pparse_digest::sha256;
use std::path::{Component, Path, PathBuf};

/// The name of the index at the root of a store.
pub const INDEX: &str = "pparse-index.txt";
/// The largest file fetched.
const MOST: u64 = 256 << 20;

/// A remote store and where its files are kept.
#[derive(Clone, Debug)]
pub struct RemoteSource {
    pub url: String,
    pub trusted: bool,
    pub mirror: PathBuf,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|c| format!("{c:02x}")).collect()
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let h = Http::open(url).map_err(|e| format!("{url}: {e}"))?;
    let n = h.len().map_err(|e| format!("{url}: {e}"))?;
    if n > MOST {
        return Err(format!("{url}: {n} bytes, more than {MOST}"));
    }
    let mut buf = vec![0; n as usize];
    let mut at = 0;
    while at < buf.len() {
        let got = h.read_at(at as u64, &mut buf[at..]).map_err(|e| format!("{url}: {e}"))?;
        if got == 0 {
            return Err(format!("{url}: it ends at {at} of {n} bytes"));
        }
        at += got;
    }
    Ok(buf)
}

/// One line of the index: the hash, the size and a relative path that stays in the store.
fn entry(line: &str) -> Option<Result<([u8; 32], u64, String), String>> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let mut it = line.splitn(3, ' ');
    let (h, size, path) = (it.next()?, it.next().unwrap_or(""), it.next().unwrap_or("").trim());
    let bad = || Err(format!("index line {line:?}: expected <sha256> <size> <path>"));
    if h.len() != 64 || path.is_empty() {
        return Some(bad());
    }
    let mut hash = [0u8; 32];
    for (i, b) in hash.iter_mut().enumerate() {
        match u8::from_str_radix(&h[2 * i..2 * i + 2], 16) {
            Ok(v) => *b = v,
            Err(_) => return Some(bad()),
        }
    }
    let Ok(size) = size.parse() else { return Some(bad()) };
    // As the Python host: plain names separated by '/', none of them '.' or '..' (Path would drop an inner '.').
    let rel = Path::new(path);
    if path.contains('\\') || path.split('/').any(|p| p.is_empty() || p == "." || p == "..") || rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return Some(Err(format!("index path {path} leaves the store")));
    }
    Some(Ok((hash, size, path.to_string())))
}

impl RemoteSource {
    pub fn new(url: &str, trusted: bool, cache: &Path) -> RemoteSource {
        let url = if url.ends_with('/') { url.to_string() } else { format!("{url}/") };
        let mirror = cache.join(hex(&sha256(url.as_bytes())));
        RemoteSource { url, trusted, mirror }
    }

    /// Bring the mirror up to date with the index. Returns the problems with single files (the rest is still used); an error when
    /// the index itself cannot be had.
    pub fn sync(&self) -> Result<Vec<(PathBuf, String)>, String> {
        if self.url.starts_with("https:") {
            return Err(format!("{}: https: needs TLS, which this host does not have", self.url));
        }
        let index = fetch(&format!("{}{INDEX}", self.url))?;
        let text = String::from_utf8(index).map_err(|_| format!("{}{INDEX}: not UTF-8", self.url))?;
        std::fs::create_dir_all(&self.mirror).map_err(|e| format!("{}: {e}", self.mirror.display()))?;
        let mut problems = Vec::new();
        let mut listed = Vec::new();
        for line in text.lines() {
            let (hash, size, path) = match entry(line) {
                None => continue,
                Some(Ok(e)) => e,
                Some(Err(e)) => {
                    problems.push((self.mirror.clone(), e));
                    continue;
                }
            };
            let local = self.mirror.join(&path);
            listed.push(local.clone());
            if std::fs::read(&local).is_ok_and(|b| sha256(&b) == hash) {
                continue;
            }
            let got = match fetch(&format!("{}{path}", self.url)) {
                Ok(b) => b,
                Err(e) => {
                    problems.push((local, e));
                    continue;
                }
            };
            if got.len() as u64 != size || sha256(&got) != hash {
                problems.push((local, format!("{}{path} does not match the hash of the index", self.url)));
                continue;
            }
            if let Some(dir) = local.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = local.with_extension(format!("tmp{}", std::process::id()));
            if std::fs::write(&tmp, &got).and_then(|_| std::fs::rename(&tmp, &local)).is_err() {
                problems.push((local, "cannot write it into the cache".to_string()));
            }
        }
        // What the index no longer lists is not used: it is removed from the mirror.
        remove_unlisted(&self.mirror, &listed);
        Ok(problems)
    }

    /// Whether a file of this source may be used, and why not.
    pub fn refuses(&self, path: &Path) -> Option<String> {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if self.trusted || !path.starts_with(&self.mirror) {
            return None;
        }
        if crate::object::NATIVE.iter().any(|e| name.ends_with(e)) {
            return Some(format!("a native plugin from {}, which is not trusted: only WASM plugins and bundles are used from it", self.url));
        }
        if name.ends_with(".pparse-rpc") {
            return Some(format!("an RPC plugin (it starts a program) from {}, which is not trusted: only WASM plugins and bundles are used from it", self.url));
        }
        if crate::discovery::source_scheme(name).is_some() {
            return Some(format!("a source (a program) from {}, which is not trusted: only WASM plugins and bundles are used from it", self.url));
        }
        None
    }
}

fn remove_unlisted(dir: &Path, listed: &[PathBuf]) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            remove_unlisted(&p, listed);
        } else if !listed.contains(&p) {
            let _ = std::fs::remove_file(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_lines() {
        let h = "ab".repeat(32);
        assert!(entry("").is_none() && entry("# a comment").is_none());
        let (hash, size, path) = entry(&format!("{h} 12 wasm/json.wasm")).unwrap().unwrap();
        assert_eq!((hash[0], size, path.as_str()), (0xab, 12, "wasm/json.wasm"));
        for bad in [format!("{h} 1 ../x"), format!("{h} 1 /etc/passwd"), format!("{h} 1 a/./b"), format!("{h} x a"), "zz 1 a".to_string()] {
            assert!(entry(&bad).unwrap().is_err(), "{bad}");
        }
    }

    #[test]
    fn untrusted_sources_refuse_native_and_rpc() {
        let s = RemoteSource::new("http://example.invalid/store", false, Path::new("/cache"));
        assert!(s.url.ends_with('/') && s.mirror.starts_with("/cache"));
        assert!(["a.so", "a.dll", "a.dylib"].iter().all(|n| s.refuses(&s.mirror.join(n)).is_some()));
        assert!(s.refuses(&s.mirror.join("a.pparse-rpc")).is_some());
        assert!(s.refuses(&s.mirror.join("a.wasm")).is_none());
        assert!(s.refuses(Path::new("/elsewhere/a.so")).is_none());
        let t = RemoteSource { trusted: true, ..s.clone() };
        assert!(t.refuses(&t.mirror.join("a.so")).is_none());
    }
}
