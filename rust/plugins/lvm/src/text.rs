//! The text of LVM's metadata: `name = value` and `name { ... }`. It comes from the disk, so there is an end to how deep and how large it can be.

use alloc::vec::Vec;

const DEEP: usize = 32;
const MOST: usize = 1 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Int(i64),
    Text(Vec<u8>),
    List(Vec<Val>),
}

#[derive(Clone, Debug, Default)]
pub struct Node {
    pub name: Vec<u8>,
    pub values: Vec<(Vec<u8>, Val)>,
    pub nodes: Vec<Node>,
}

impl Node {
    pub fn node(&self, name: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.name == name.as_bytes())
    }
    /// The nodes in the one with this name.
    pub fn all(&self, name: &str) -> &[Node] {
        self.node(name).map_or(&[], |n| &n.nodes)
    }
    pub fn get(&self, name: &str) -> Option<&Val> {
        self.values.iter().find(|(k, _)| k == name.as_bytes()).map(|(_, v)| v)
    }
    pub fn int(&self, name: &str) -> Option<u64> {
        if let Some(Val::Int(n)) = self.get(name) { u64::try_from(*n).ok() } else { None }
    }
    pub fn text(&self, name: &str) -> &[u8] {
        if let Some(Val::Text(t)) = self.get(name) { t } else { &[] }
    }
    pub fn list(&self, name: &str) -> &[Val] {
        if let Some(Val::List(l)) = self.get(name) { l } else { &[] }
    }
    pub fn has(&self, name: &str, word: &[u8]) -> bool {
        self.list(name).iter().any(|v| matches!(v, Val::Text(t) if t == word))
    }
}

struct Parser<'a> {
    b: &'a [u8],
    at: usize,
    count: usize,
}

impl Parser<'_> {
    fn peek(&self) -> u8 {
        self.b.get(self.at).copied().unwrap_or(0)
    }
    /// Go on to what isn't a space or a comment.
    fn space(&mut self) -> u8 {
        loop {
            match self.peek() {
                b' ' | b'\t' | b'\r' | b'\n' => self.at += 1,
                b'#' => self.at += self.b[self.at..].iter().position(|c| *c == b'\n').unwrap_or(self.b.len() - self.at),
                c => return c,
            }
        }
    }
    fn word(&mut self) -> &[u8] {
        let rest = &self.b[self.at..];
        let n = rest.iter().position(|c| !(c.is_ascii_alphanumeric() || b"_-+.@/".contains(c))).unwrap_or(rest.len());
        self.at += n;
        &rest[..n]
    }
    fn one(&mut self) -> Option<()> {
        self.count += 1;
        (self.count <= MOST).then_some(())
    }
    fn value(&mut self) -> Option<Val> {
        self.one()?;
        match self.space() {
            b'"' => {
                self.at += 1;
                let mut out = Vec::new();
                loop {
                    match self.b.get(self.at)? {
                        b'"' => break,
                        b'\\' => {
                            out.push(*self.b.get(self.at + 1)?);
                            self.at += 2;
                        }
                        c => {
                            out.push(*c);
                            self.at += 1;
                        }
                    }
                }
                self.at += 1;
                Some(Val::Text(out))
            }
            b'[' => {
                self.at += 1;
                let mut out = Vec::new();
                loop {
                    match self.space() {
                        b']' => break,
                        b',' => self.at += 1,
                        // A list in a list isn't written.
                        b'[' => return None,
                        _ => out.push(self.value()?),
                    }
                }
                self.at += 1;
                Some(Val::List(out))
            }
            _ => {
                let w = core::str::from_utf8(self.word()).ok()?;
                Some(Val::Int(w.parse().ok()?))
            }
        }
    }
    fn inside(&mut self, to: &mut Node, deep: usize) -> Option<()> {
        loop {
            match self.space() {
                0 => return (deep == 0).then_some(()),
                b'}' if deep > 0 => {
                    self.at += 1;
                    return Some(());
                }
                _ => {}
            }
            let name = self.word().to_vec();
            self.one()?;
            match self.space() {
                _ if name.is_empty() => return None,
                b'{' if deep < DEEP => {
                    self.at += 1;
                    let mut n = Node { name, ..Node::default() };
                    self.inside(&mut n, deep + 1)?;
                    to.nodes.push(n);
                }
                b'=' => {
                    self.at += 1;
                    let v = self.value()?;
                    to.values.push((name, v));
                }
                _ => return None,
            }
        }
    }
}

/// The whole text, up to its end or the first 0.
pub fn parse(b: &[u8]) -> Option<Node> {
    let b = &b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())];
    let mut out = Node::default();
    Parser { b, at: 0, count: 0 }.inside(&mut out, 0)?;
    Some(out)
}
