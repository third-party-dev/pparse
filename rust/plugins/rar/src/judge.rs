//! Is a hit of the signature an archive (spec/hunting.md, "judge")? Its blocks follow one another by their sizes, up to the one that says that it is the last.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::Judged;
use pparse_sdk::look::{Look, Seen, no};
use pparse_sdk::msg::Input;

use crate::header::{Kind, frame, parse};

/// The first read, and the ones behind data that is passed over. Archives with more files are left to the parser.
const PIECES: [u64; 7] = [8 << 10, 4 << 10, 4 << 10, 4 << 10, 4 << 10, 4 << 10, 4 << 10];

pub fn judge(start: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let parts: Vec<(u64, &[u8])> = look.all().collect();
    let Some((_, b)) = parts.first() else { return look.read(&[(start, PIECES[0])]) };
    let five = match b.get(6..8) {
        Some([0, _]) => false,
        Some([1, 0]) => true,
        _ => return no(),
    };
    let mut at = start + 7 + u64::from(five);
    let mut blocks = 0;
    // Up to where it was read. The data of a file is passed over, and only the next block proves it.
    let mut read = at;
    let seen = |end, exact, at: u64, evidence| look.is(Seen { start, end, exact, checked: at - start, evidence, variant: None });
    loop {
        let rest = parts.iter().rev().find(|(from, d)| *from <= at && at < from + d.len() as u64).map_or(&[][..], |(from, d)| &d[(at - from) as usize..]);
        let whole = match frame(rest, five) {
            Err(_) if blocks == 0 => return no(),
            Err(_) => return seen(Some(at), false, read, vec!["blocks", "damaged"]),
            Ok(n) => n.and_then(|(n, _)| rest.get(..n)),
        };
        let Some(h) = whole else {
            if at + rest.len() as u64 >= look.to {
                return seen(None, false, read, vec!["blocks", "cut"]);
            }
            if parts.len() == PIECES.len() || parts.last().is_some_and(|p| p.0 == at) {
                return seen(None, false, read, vec!["blocks"]);
            }
            let mut ask: Vec<(u64, u64)> = parts.iter().map(|(from, d)| (*from, d.len() as u64)).collect();
            ask.push((at, PIECES[parts.len()]));
            return look.read(&ask);
        };
        let block = match parse(h, five) {
            Ok(b) => b,
            Err(_) if blocks == 0 => return no(),
            Err(_) => return seen(Some(at), false, read, vec!["blocks", "damaged"]),
        };
        at += h.len() as u64;
        read = at;
        blocks += 1;
        match block.kind {
            Kind::End => return seen(Some(at), true, at, vec!["blocks", "end-block"]),
            Kind::Crypt => return seen(None, false, at, vec!["blocks"]),
            Kind::Main if block.main.encrypted => return seen(None, false, at, vec!["blocks"]),
            _ => {}
        }
        match at.checked_add(block.data) {
            Some(next) if next <= look.to => at = next,
            _ => return seen(None, false, at, vec!["blocks", "cut"]),
        }
    }
}
