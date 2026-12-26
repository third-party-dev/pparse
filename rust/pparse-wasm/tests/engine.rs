//! What pparse and yannt rely on, for the engine of this build: `cargo test -p pparse-wasm --features wasmi`.
//! That it takes exactly the profile is tested by tools/wasm-profile, and the plugins themselves by the packages that have them.
#![cfg(feature = "wasmi")]

use pparse_wasm::{Bounds, Cause, Instance, Kind, Refused, engine};

const BOUNDS: Bounds = Bounds { fuel: 100_000, memory: 4 << 16, table: 10 };

fn section(id: u8, content: &[u8]) -> Vec<u8> {
    [&[id, content.len() as u8], content].concat()
}

fn named(name: &str) -> Vec<u8> {
    [&[name.len() as u8], name.as_bytes()].concat()
}

/// One page of memory, a table of `table` entries, and the functions.
fn module(table: u8) -> Vec<u8> {
    // (name, type, code)
    let functions: [(&str, u8, &[u8]); 6] = [
        ("negate", 1, &[0x41, 0, 0x20, 0, 0x6b]),                         // 0 - a
        ("pack", 2, &[0x20, 0, 0xad, 0x42, 32, 0x86, 0x20, 1, 0xad, 0x84]), // a << 32 | b
        ("forever", 0, &[0x03, 0x40, 0x0c, 0, 0x0b]),
        ("deeper", 0, &[0x10, 3]),
        ("grow", 1, &[0x20, 0, 0x40, 0]),
        ("crash", 0, &[0x00]),
    ];
    let types = section(1, &[3, 0x60, 0, 0, 0x60, 1, 0x7f, 1, 0x7f, 0x60, 2, 0x7f, 0x7f, 1, 0x7e]);
    let uses = section(3, &[&[functions.len() as u8][..], &functions.map(|f| f.1)].concat());
    let mut exports = [&[functions.len() as u8 + 1][..], &named("memory"), &[2, 0]].concat();
    let mut code = vec![functions.len() as u8];
    for (n, (name, _, body)) in functions.iter().enumerate() {
        exports.extend([&named(name)[..], &[0, n as u8]].concat());
        code.extend([&[body.len() as u8 + 2, 0], *body, &[0x0b]].concat());
    }
    [&b"\0asm\x01\0\0\0"[..], &types, &uses, &section(4, &[1, 0x70, 0, table]), &section(5, &[1, 0, 1]), &section(7, &exports), &section(10, &code)].concat()
}

fn instance(bounds: Bounds) -> Box<dyn Instance> {
    engine().module(&module(1)).unwrap().instance(bounds).unwrap()
}

fn cause(i: &mut Box<dyn Instance>, name: &str) -> Cause {
    let f = i.export(name, 0, Kind::Nothing).unwrap();
    let e = i.call(f, &[]).unwrap_err();
    assert!(!e.text.is_empty() && !e.text.contains('\n'), "{e:?}");
    e.cause
}

#[test]
fn numbers_keep_their_sign() {
    let mut i = instance(BOUNDS);
    let (negate, pack) = (i.export("negate", 1, Kind::I32).unwrap(), i.export("pack", 2, Kind::I64).unwrap());
    assert_eq!((i.call(negate, &[7]), i.call(negate, &[-7]), i.call(negate, &[i32::MIN])), (Ok(-7), Ok(7), Ok(i32::MIN.into())));
    assert_eq!((i.call(pack, &[1, 2]), i.call(pack, &[-1, -1])), (Ok(1 << 32 | 2), Ok(-1)));
}

#[test]
fn an_export_has_exactly_its_type() {
    let mut i = instance(BOUNDS);
    for (name, arguments, result) in [("negate", 0, Kind::I32), ("negate", 2, Kind::I32), ("negate", 1, Kind::I64), ("negate", 1, Kind::Nothing), ("crash", 0, Kind::I32), ("memory", 0, Kind::Nothing), ("none", 0, Kind::Nothing)] {
        assert_eq!(i.export(name, arguments, result), None, "{name} {arguments} {result:?}");
    }
}

#[test]
fn memory_is_only_what_is_there() {
    let mut i = instance(BOUNDS);
    assert!(i.has_memory());
    assert!(i.write(65_530, b"abcdef"));
    assert_eq!(i.read(65_529, 7).unwrap(), b"\0abcdef");
    assert!(!i.write(65_531, b"abcdef"));
    assert_eq!(i.read(65_530, 6).unwrap(), b"abcdef", "a write that fails writes nothing");
    for (at, length) in [(65_530, 7), (65_537, 0), (0, usize::MAX), (usize::MAX, 1), (usize::MAX, usize::MAX)] {
        assert_eq!(i.read(at, length), None);
    }
    assert_eq!(i.read(65_536, 0).unwrap(), b"");
}

#[test]
fn why_it_stopped() {
    assert_eq!(cause(&mut instance(BOUNDS), "forever"), Cause::Fuel);
    assert_eq!(cause(&mut instance(Bounds { fuel: 1 << 34, ..BOUNDS }), "deeper"), Cause::Stack);
    assert_eq!(cause(&mut instance(BOUNDS), "crash"), Cause::Trap);
    // A module that is refused memory gets -1, as the standard says. If it crashes then, that is why.
    let mut i = instance(BOUNDS);
    let grow = i.export("grow", 1, Kind::I32).unwrap();
    assert_eq!((i.call(grow, &[3]), i.call(grow, &[1])), (Ok(1), Ok(-1)));
    assert_eq!(cause(&mut i, "crash"), Cause::Memory);
}

#[test]
fn calls_share_the_fuel() {
    let mut i = instance(Bounds { fuel: 1_000, ..BOUNDS });
    let negate = i.export("negate", 1, Kind::I32).unwrap();
    let calls = |i: &mut Box<dyn Instance>| (0..10_000).take_while(|_| i.call(negate, &[1]).is_ok()).count();
    let first = calls(&mut i);
    assert!((1..1_000).contains(&first), "{first}");
    assert_eq!(calls(&mut i), 0);
    // The first call can cost more: wasmi translates a function when it is needed.
    i.refuel();
    let second = calls(&mut i);
    assert!((first..1_000).contains(&second), "{first} {second}");
    i.refuel();
    assert_eq!(calls(&mut i), second);
}

#[test]
fn modules_that_are_refused() {
    let why = |bytes: &[u8]| engine().module(bytes).err().unwrap();
    assert!(matches!(why(b"no module"), Refused::Invalid(_)));
    let whole = module(1);
    assert!(matches!(why(&whole[..whole.len() - 1]), Refused::Invalid(_)));
    // Two imports: env.a and env.b, functions of the first type.
    let imports = section(2, &[&[2][..], &named("env"), &named("a"), &[0, 0], &named("env"), &named("b"), &[0, 0]].concat());
    let bytes = [&b"\0asm\x01\0\0\0"[..], &section(1, &[1, 0x60, 0, 0]), &imports].concat();
    assert_eq!(why(&bytes), Refused::Imports { count: 2, first: ("env".into(), "a".into()) });
}

#[test]
fn what_is_too_large_does_not_start() {
    assert!(engine().module(&module(10)).unwrap().instance(BOUNDS).is_ok());
    assert!(engine().module(&module(11)).unwrap().instance(BOUNDS).is_err());
    assert_eq!(engine().module(&module(1)).unwrap().instance(Bounds { memory: 65_535, ..BOUNDS }).err().unwrap().cause, Cause::Memory);
}
