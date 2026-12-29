//! The grammar of unipaths. Following them is tested on both hosts in python/tests/test_unipath.py.

use pparse_core::{PartKind, parse_part, parse_unipath};

#[test]
fn parts_of_a_chain() {
    let p = parse_unipath(&["file:///a/b%23c.gz#dat+gzip:/?id.index=1", "ns+safetensors:/x%2Fy%ff?is.size=4&hint.a=b%26c"]).unwrap();
    assert_eq!((p[0].kind, &p[0].name[..]), (PartKind::File, &b"/a/b#c.gz"[..]));
    assert_eq!((p[1].kind, p[1].driver.as_str(), p[1].id("index")), (PartKind::Dat, "gzip", Some("1")));
    assert_eq!((p[2].kind, &p[2].name[..]), (PartKind::Ns, &b"x/y\xff"[..]));
    assert_eq!(p[2].filters, [("is.size".into(), "4".into()), ("hint.a".into(), "b&c".into())]);
}

#[test]
fn a_plain_first_part_has_no_escapes() {
    assert_eq!(parse_unipath(&["dir/a%20b?c"]).unwrap()[0].name, b"dir/a%20b?c");
    for url in ["file:/a", "file:///a", "file://localhost/a"] {
        assert_eq!(parse_part(url).unwrap().name, b"/a", "{url}");
    }
}

#[test]
fn a_part_of_a_disk() {
    let p = parse_part("dev+gpt:/?id.index=2&is.size=4").unwrap();
    assert_eq!((p.kind, p.kind.name(), p.driver.as_str(), p.id("index")), (PartKind::Dev, "dev", "gpt", Some("2")));
}

#[test]
fn malformed() {
    let bad = [
        "", "#ns+tar:/x", "ns+tar:/x", "a#b", "a#file:///b", "a#ns:/x", "a#ns+:/x", "a#http://b/", "a#ns+tar:x", "a#dat+gzip:/x", "a#ns+tar:/x?size=3",
        "a#dat:/?x=1", "a#dev:/", "a#dev+gpt:/x", "a#dev+gpt:/?x=1", "file://host/a", "file:a", "file:///a?x=1", "a#ns+tar:/%", "a#ns+tar:/%g0", "a#ns+tar:/x?id.a=%ff", "a#ns+tar:/%é",
    ];
    for b in bad {
        assert!(parse_unipath(&[b]).is_err(), "{b}");
    }
    assert!(parse_unipath(&[]).is_err());
}
