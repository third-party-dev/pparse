use pparse_digest::*;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
}

#[test]
fn crc_check_values() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32c(b"123456789"), 0xE306_9283);
    assert_eq!(crc32(b""), 0);
    assert_eq!(crc32c(&[0u8; 32]), 0x8A91_36AA); // RFC 3720 B.4
    assert_eq!(crc32c(&[0xffu8; 32]), 0x62A8_AB43);
}

#[test]
fn sha256_published() {
    assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    assert_eq!(
        hex(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
        "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
    );
    let mut h = Sha256::new();
    for _ in 0..1_000_000 {
        h.update(b"a");
    }
    assert_eq!(hex(&h.finalize()), "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
}

#[test]
fn random_vs_python() {
    let vectors: &[(&str, u32, u32, &str)] = include!("random_vectors.in");
    for &(d, a, b, s) in vectors {
        let d = unhex(d);
        assert_eq!(crc32(&d), a);
        assert_eq!(crc32c(&d), b);
        assert_eq!(hex(&sha256(&d)), s);
        // Streaming in odd-sized pieces must agree.
        for step in [1usize, 3, 63, 64, 65] {
            let (mut x, mut y, mut z) = (Crc32::new(), Crc32c::new(), Sha256::new());
            for c in d.chunks(step) {
                x.update(c);
                y.update(c);
                z.update(c);
            }
            assert_eq!((x.value(), y.value(), hex(&z.finalize())), (a, b, s.to_string()));
        }
    }
}

#[test]
fn crc_resume() {
    let mut a = Crc32::new();
    a.update(b"1234");
    let mut b = Crc32::from_value(a.value());
    b.update(b"56789");
    assert_eq!(b.value(), 0xCBF4_3926);
}
