//! The vectors that both hosts share (spec/identity.md).

use pparse_core::identity::{self, Uuid};
use pparse_core::{NodeRef, Store};

#[test]
fn vectors() {
    let unhex = |s: &str| -> Vec<u8> { (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect() };
    let mut n = 0;
    for line in include_str!("../../../spec/vectors/identity.txt").lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = line.split('\t').collect();
        n += 1;
        match f[0] {
            "locator" => {
                assert_eq!(identity::canonical(&[f[1]], b"/work").unwrap(), f[2]);
                assert_eq!(identity::locator(f[2]).to_string(), f[3]);
                assert_eq!(identity::canonical(&[f[2]], b"/elsewhere").unwrap(), f[2]);
            }
            "data" => assert_eq!(identity::data_id(&pparse_digest::sha256(&unhex(f[1]))).to_string(), f[2]),
            _ => {
                let r = NodeRef { id: f[2].parse().unwrap(), generation: f[3].parse().unwrap() };
                assert_eq!(identity::node_id(Uuid::parse(f[1]).unwrap(), r).to_string(), f[4]);
            }
        }
    }
    assert!(n > 15);
}

#[test]
fn a_dump_keeps_the_id_of_its_parse() {
    let mut s = Store::new();
    let plain = s.dump();
    s.set_parse_id(Some(Uuid::v4([7; 16])));
    assert_ne!(s.dump(), plain);
    assert_eq!(Store::import(&s.dump()).unwrap().parse_id(), s.parse_id());
    assert_eq!(Store::import(&plain).unwrap().parse_id(), None);
}
