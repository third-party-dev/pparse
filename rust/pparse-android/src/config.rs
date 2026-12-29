//! For which devices a value is: the qualifiers as they are in the name of a folder of resources, such as `de-rAT-night-xhdpi-v26`.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

fn pick(n: u8, names: &[(u8, &'static str)]) -> Option<&'static str> {
    names.iter().find(|x| x.0 == n).map(|x| x.1)
}

/// A language has two letters, or three of five bits each; a region counts from `0`.
fn letters(b: &[u8], base: u8) -> String {
    let (x, y) = (b[0], b[1]);
    let all = if x & 0x80 == 0 { [x, y, 0] } else { [y & 31, y >> 5 | (x & 3) << 3, x >> 2 & 31].map(|n| base + n) };
    all.iter().filter(|c| c.is_ascii_alphanumeric()).map(|c| *c as char).collect()
}

fn ascii(b: &[u8]) -> String {
    b.iter().take_while(|c| c.is_ascii_alphanumeric()).map(|c| *c as char).collect()
}

pub fn text(config: &[u8]) -> String {
    // The structure has grown with the versions of Android: what an old one doesn't have is zero.
    let mut b = [0u8; 64];
    let n = config.len().min(64);
    b[..n].copy_from_slice(&config[..n]);
    let u16_at = |at: usize| u16::from_le_bytes([b[at], b[at + 1]]);
    let mut out: Vec<String> = Vec::new();
    let mut number = |before: &str, n: u16, after: &str| {
        let mut s = String::new();
        let _ = write!(s, "{before}{n}{after}");
        out.extend((n != 0).then_some(s));
    };
    number("mcc", u16_at(4), "");
    match u16_at(6) {
        // The network with the number 0.
        0xffff => out.push("mnc0".into()),
        n => number("mnc", n, ""),
    }
    let (language, region) = (letters(&b[8..10], b'a'), letters(&b[10..12], b'0'));
    let (script, variant, numbering) = (if b[52] == 0 { ascii(&b[36..40]) } else { String::new() }, ascii(&b[40..48]), ascii(&b[53..61]));
    if script.is_empty() && variant.is_empty() && numbering.is_empty() {
        out.extend((!language.is_empty()).then(|| language.clone()));
        if !region.is_empty() {
            out.push(["r", &region].concat());
        }
    } else {
        let mut s = ["b+", &language].concat();
        for part in [&script, &region, &variant] {
            if !part.is_empty() {
                s.push('+');
                s.push_str(part);
            }
        }
        if !numbering.is_empty() {
            s.push_str("+u+nu+");
            s.push_str(&numbering);
        }
        out.push(s);
    }
    let mut add = |name: Option<&str>| out.extend(name.map(String::from));
    let (layout, mode, input) = (b[28], b[29], b[18]);
    add(pick(b[19] & 3, &[(1, "neuter"), (2, "feminine"), (3, "masculine")]));
    add(pick(layout >> 6, &[(1, "ldltr"), (2, "ldrtl")]));
    let mut number = |before: &str, n: u16, after: &str| {
        let mut s = String::new();
        let _ = write!(s, "{before}{n}{after}");
        out.extend((n != 0).then_some(s));
    };
    number("sw", u16_at(30), "dp");
    number("w", u16_at(32), "dp");
    number("h", u16_at(34), "dp");
    let mut add = |name: Option<&str>| out.extend(name.map(String::from));
    add(pick(layout & 15, &[(1, "small"), (2, "normal"), (3, "large"), (4, "xlarge")]));
    add(pick(layout >> 4 & 3, &[(1, "notlong"), (2, "long")]));
    add(pick(b[48] & 3, &[(1, "notround"), (2, "round")]));
    add(pick(b[49] & 3, &[(1, "nowidecg"), (2, "widecg")]));
    add(pick(b[49] >> 2 & 3, &[(1, "lowdr"), (2, "highdr")]));
    add(pick(b[12], &[(1, "port"), (2, "land"), (3, "square")]));
    add(pick(mode & 15, &[(2, "desk"), (3, "car"), (4, "television"), (5, "appliance"), (6, "watch"), (7, "vrheadset")]));
    add(pick(mode >> 4 & 3, &[(1, "notnight"), (2, "night")]));
    match u16_at(14) {
        0 => {}
        n => {
            let known = [(120, "ldpi"), (160, "mdpi"), (213, "tvdpi"), (240, "hdpi"), (320, "xhdpi"), (480, "xxhdpi"), (640, "xxxhdpi"), (0xfffe, "anydpi"), (0xffff, "nodpi")];
            let mut s = String::new();
            let _ = match known.iter().find(|k| k.0 == n) {
                Some(k) => write!(s, "{}", k.1),
                None => write!(s, "{n}dpi"),
            };
            out.push(s);
        }
    }
    let mut add = |name: Option<&str>| out.extend(name.map(String::from));
    add(pick(b[13], &[(1, "notouch"), (2, "stylus"), (3, "finger")]));
    add(pick(input & 3, &[(1, "keysexposed"), (2, "keyshidden"), (3, "keyssoft")]));
    add(pick(b[16], &[(1, "nokeys"), (2, "qwerty"), (3, "12key")]));
    add(pick(input >> 2 & 3, &[(1, "navexposed"), (2, "navhidden")]));
    add(pick(b[17], &[(1, "nonav"), (2, "dpad"), (3, "trackball"), (4, "wheel")]));
    let (w, h, sdk, minor) = (u16_at(20), u16_at(22), u16_at(24), u16_at(26));
    let mut s = String::new();
    if (w, h) != (0, 0) {
        let _ = write!(s, "{w}x{h}");
        out.push(core::mem::take(&mut s));
    }
    if sdk != 0 {
        let _ = write!(s, "v{sdk}");
        if minor != 0 {
            let _ = write!(s, ".{minor}");
        }
        out.push(s);
    }
    out.join("-")
}
