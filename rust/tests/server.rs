//! The program as a shell starts it: frames in and out, cancelling, and what is not a frame.

use pparse_view::frames;
use serde_json::{Value as Json, json};
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

struct P(Child, Option<ChildStdin>, ChildStdout);

fn start(file: Option<&str>) -> P {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
    let mut c = Command::new(env!("CARGO_BIN_EXE_pparse-view"));
    c.arg("serve").args(["--plugins", &format!("{root}/../pparse/rust/target/release")]);
    if let Some(f) = file {
        c.arg(format!("{root}/{f}"));
    }
    // Never the notes of whoever runs this.
    c.env("PPARSE_VIEW_DATA", concat!(env!("CARGO_TARGET_TMPDIR"), "/data"));
    let mut c = c.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (i, o) = (c.stdin.take(), c.stdout.take().unwrap());
    P(c, i, o)
}

impl P {
    fn send(&mut self, q: Json) {
        frames::write(self.1.as_mut().unwrap(), &frames::json(&q)).unwrap();
    }
    fn next(&mut self) -> Option<Json> {
        let (k, b) = frames::read(&mut self.2).unwrap()?;
        Some(frames::open(k, &b).unwrap().0)
    }
    fn answer(&mut self, id: u64) -> Json {
        loop {
            let v = self.next().expect("an answer");
            if v["id"] == json!(id) && v["tell"].is_null() {
                return v;
            }
        }
    }
}

#[test]
fn a_conversation() {
    let mut p = start(Some("fixtures/run.tar.gz"));
    p.send(json!({"id": 1, "ask": "attach", "view": "a"}));
    p.send(json!({"id": 2, "ask": "nonsense"}));
    p.send(json!({"id": 3, "ask": "select", "layer": 1, "offset": 3, "view": "a"}));
    assert_eq!(p.answer(1)["ok"]["file"], "run.tar.gz");
    assert!(p.answer(2)["error"].as_str().unwrap().contains("nonsense"));
    assert_eq!(p.answer(3)["ok"]["by"], "a");
    assert_eq!(p.next().unwrap()["tell"], "selection");
    // A request that is cancelled before its turn is not worked on, and the one after it is.
    p.send(json!({"ask": "cancel", "request": 4}));
    p.send(json!({"id": 4, "ask": "attach"}));
    p.send(json!({"id": 5, "ask": "attach"}));
    assert_eq!(p.answer(4), json!({"id": 4, "cancelled": true}));
    assert!(p.answer(5)["ok"].is_object());
    // The end of the input ends the program.
    p.1 = None;
    assert!(p.next().is_none());
    assert!(p.0.wait().unwrap().success());
}

#[test]
fn a_file_that_cannot_be_opened_is_said() {
    let mut p = start(Some("fixtures/not-there"));
    p.send(json!({"id": 1, "ask": "attach"}));
    assert!(p.answer(1)["error"].as_str().unwrap().contains("No such file"));
    // Trying again tells the same, and all hear of it.
    p.send(json!({"id": 9, "ask": "attach", "again": true}));
    assert_eq!(p.next().unwrap()["tell"], "opened");
    assert!(p.answer(9)["error"].is_string());
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../fixtures/run.tar.gz");
    p.send(json!({"id": 2, "ask": "open", "path": root}));
    assert_eq!(p.answer(2)["ok"]["open"], true);
    p.1 = None;
    p.0.wait().unwrap();
}

#[test]
fn what_is_no_frame_ends_the_connection_and_nothing_else() {
    // A small generator of random numbers, always the same.
    let mut x = 88172645463325252u64;
    let mut random = move || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x };
    let mut threads = Vec::new();
    for _ in 0..24 {
        let seed = random();
        threads.push(std::thread::spawn(move || {
            let mut x = seed | 1;
            let mut random = move || { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x };
            let mut p = start(Some("fixtures/run.tar.gz"));
            let mut data = Vec::new();
            for i in 0..20 {
                let asks = ["attach", "rows", "node", "load", "path", "bytes", "claims", "select", "step", "layers", "measure", "keep", "cancel"];
                let mut f = frames::json(&json!({"id": i, "ask": asks[random() as usize % asks.len()], "node": [random() % 12, 0], "layer": random() % 4, "offset": random() % 11000, "length": random() % 100_000, "by": random() as i64, "range": [random(), random()]}));
                if i > 10 {
                    let at = random() as usize % f.len();
                    f[at] ^= 1 << (random() % 8);
                }
                data.extend(f);
            }
            let mut input = p.1.take().unwrap();
            let writer = std::thread::spawn(move || { let _ = input.write_all(&data); });
            let mut out = Vec::new();
            p.2.read_to_end(&mut out).unwrap();
            writer.join().unwrap();
            assert!(p.0.wait().unwrap().success());
            // All that comes back is whole frames.
            let mut r = &out[..];
            while let Some((k, b)) = frames::read(&mut r).unwrap() {
                frames::open(k, &b).unwrap();
            }
        }));
    }
    threads.into_iter().for_each(|t| t.join().unwrap());
}
