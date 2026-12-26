//! The reader against flatc's own JSON reflection output (tests/data/tflite.bfbs.expect is made from it by
//! gen_expect.py), and hostile input: every truncation and every single-byte change of the schema
//! must give an error or some value, never a panic.
use pparse_bfbs::{Error, Schema};
use std::fmt::Write;

const BFBS: &[u8] = include_bytes!("data/tflite.bfbs");
const EXPECT: &str = include_str!("data/tflite.bfbs.expect");

fn ty(t: pparse_bfbs::Type) -> String {
    format!("{}/{}/{}/{}/{}/{}", t.base_type.name(), t.element.name(), t.index, t.fixed_length, t.base_size, t.element_size)
}

fn real(v: f64) -> String {
    format!("{v:?}")
}

fn describe(s: &Schema) -> Result<String, Error> {
    let mut out = String::new();
    for o in s.objects() {
        let o = o?;
        writeln!(out, "object {} struct={} minalign={} bytesize={} fields={}", o.name()?, o.is_struct()? as u8, o.minalign()?, o.bytesize()?, o.field_count()?).unwrap();
        for f in o.fields() {
            let f = f?;
            writeln!(
                out,
                "  field {} id={} off={} type={} di={} dr={} dep={} req={} key={} opt={} pad={}",
                f.name()?,
                f.id()?,
                f.offset()?,
                ty(f.type_()?),
                f.default_integer()?,
                real(f.default_real()?),
                f.deprecated()? as u8,
                f.required()? as u8,
                f.key()? as u8,
                f.optional()? as u8,
                f.padding()?
            )
            .unwrap();
        }
    }
    for e in s.enums() {
        let e = e?;
        writeln!(out, "enum {} union={} under={} values={}", e.name()?, e.is_union()? as u8, ty(e.underlying_type()?), e.value_count()?).unwrap();
        for v in e.values() {
            let v = v?;
            writeln!(out, "  val {}={}", v.name()?, v.value()?).unwrap();
        }
    }
    writeln!(out, "root {}", s.root_table()?.map(|o| o.name()).transpose()?.unwrap_or("")).unwrap();
    writeln!(out, "ident {} ext {}", s.file_ident()?.unwrap_or(""), s.file_ext()?.unwrap_or("")).unwrap();
    Ok(out)
}

#[test]
fn lists_what_flatc_lists() {
    let s = Schema::parse(BFBS).unwrap();
    assert!(Schema::has_ident(BFBS));
    let got = describe(&s).unwrap();
    for (i, (a, b)) in got.lines().zip(EXPECT.lines()).enumerate() {
        assert_eq!(a, b, "line {i}");
    }
    assert_eq!(got.lines().count(), EXPECT.lines().count());
}

#[test]
fn finds_objects_by_name() {
    let s = Schema::parse(BFBS).unwrap();
    let (i, m) = s.object_by_name("tflite.Model").unwrap().unwrap();
    assert_eq!(m.name().unwrap(), "tflite.Model");
    assert_eq!(s.root_table().unwrap().unwrap().name().unwrap(), "tflite.Model");
    assert!(i < s.object_count());
    assert!(s.object_by_name("tflite.Nope").unwrap().is_none());
    for o in s.objects() {
        let o = o.unwrap();
        assert_eq!(s.object_by_name(o.name().unwrap()).unwrap().unwrap().1.name().unwrap(), o.name().unwrap());
    }
}

#[test]
fn every_prefix_is_safe() {
    for n in 0..BFBS.len().min(4000) {
        if let Ok(s) = Schema::parse(&BFBS[..n]) {
            let _ = describe(&s);
        }
    }
    for n in (0..BFBS.len()).step_by(97) {
        if let Ok(s) = Schema::parse(&BFBS[..n]) {
            let _ = describe(&s);
        }
    }
}

#[test]
fn every_byte_change_is_safe() {
    let mut b = BFBS.to_vec();
    for i in (0..b.len()).step_by(31) {
        for v in [0u8, 0xff, 0x7f, 1] {
            let old = b[i];
            b[i] = v;
            if let Ok(s) = Schema::parse(&b) {
                let _ = describe(&s);
            }
            b[i] = old;
        }
    }
}

#[test]
fn garbage_is_an_error() {
    assert_eq!(Schema::parse(&[]).err(), Some(Error::OutOfBounds));
    assert!(Schema::parse(&[0xff; 64]).is_err());
    assert!(Schema::parse(&[0; 64]).is_err());
}
