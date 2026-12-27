//! Reads the shared cases (spec/vectors/hunt.json) without a dependency. For the tests of pparse-hunt and pparse-core.
#![allow(dead_code)]

use pparse_hunt::Bounds;

/// Just enough JSON for hunt.json.
#[derive(Debug, Clone, PartialEq)]
pub enum J {
    Null,
    Number(u64),
    Text(String),
    List(Vec<J>),
    Map(Vec<(String, J)>),
}

impl J {
    pub fn parse(s: &mut &[u8]) -> J {
        let skip = |s: &mut &[u8]| *s = s.trim_ascii_start();
        skip(s);
        let c = s[0];
        match c {
            b'{' | b'[' => {
                let (mut list, mut map) = (vec![], vec![]);
                *s = &s[1..];
                loop {
                    skip(s);
                    match s[0] {
                        b'}' => {
                            *s = &s[1..];
                            return J::Map(map);
                        }
                        b']' => {
                            *s = &s[1..];
                            return J::List(list);
                        }
                        b',' => *s = &s[1..],
                        _ if c == b'[' => list.push(J::parse(s)),
                        _ => {
                            let J::Text(key) = J::parse(s) else { panic!() };
                            skip(s);
                            *s = &s[1..];
                            map.push((key, J::parse(s)));
                        }
                    }
                }
            }
            b'"' => {
                let mut out = vec![];
                *s = &s[1..];
                while s[0] != b'"' {
                    *s = &s[usize::from(s[0] == b'\\')..];
                    out.push(s[0]);
                    *s = &s[1..];
                }
                *s = &s[1..];
                J::Text(String::from_utf8(out).unwrap())
            }
            _ => {
                let n = s.iter().position(|c| !c.is_ascii_alphanumeric()).unwrap();
                let word = std::str::from_utf8(&s[..n]).unwrap();
                *s = &s[n..];
                word.parse().map_or(J::Null, J::Number)
            }
        }
    }

    pub fn get(&self, key: &str) -> &J {
        let J::Map(m) = self else { panic!() };
        &m.iter().find(|(k, _)| k == key).unwrap().1
    }

    pub fn list(&self) -> &[J] {
        if let J::List(l) = self { l } else { &[] }
    }

    pub fn number(&self) -> u64 {
        if let J::Number(n) = self { *n } else { panic!("{self:?}") }
    }

    pub fn text(&self) -> &str {
        if let J::Text(t) = self { t } else { panic!("{self:?}") }
    }

    pub fn hex(&self) -> Vec<u8> {
        let t = self.text();
        (0..t.len()).step_by(2).map(|n| u8::from_str_radix(&t[n..n + 2], 16).unwrap()).collect()
    }

    pub fn bounds(&self) -> Bounds {
        Bounds { from: self.list()[0].number(), to: self.list()[1].number() }
    }
}

/// One list of the shared cases.
pub fn cases(list: &str) -> Vec<J> {
    let text = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../spec/vectors/hunt.json")).unwrap();
    let J::List(cases) = J::parse(&mut &text[..]).get(list).clone() else { panic!() };
    cases
}
