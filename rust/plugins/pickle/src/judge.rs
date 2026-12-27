//! Does a pickle begin at a hit of PROTO (spec/hunting.md, "judge")? The opcodes are read and what they do to the stack is counted; none is run. STOP is
//! the end.

use alloc::vec;
use alloc::vec::Vec;
use pparse_sdk::look::{Look, Seen, no};
use pparse_sdk::msg::Input;
use pparse_sdk::Judged;

use crate::{Parsed, parse_op};

/// How much is read at once: from the start, and then where the walk is. Payloads are passed over.
const PIECES: [u64; 4] = [4 << 10, 28 << 10, 32 << 10, 32 << 10];
/// Fewer opcodes than this and then a wrong one: that is chance.
const SOME: u64 = 24;
/// And with fewer than this before a payload that is longer than all that follows.
const FEW: u64 = 4;
/// More than this and no end of the line, or of a short payload.
const LINE: usize = 8 << 10;
/// More than this is left to the parser: a judge is also asked about files that are nothing but marks.
const MANY: u64 = 8192;
const DEEP: usize = 200;

/// Values, and what is made of them, in the smallest pickle that is one.
const LEAST: u64 = 3;

pub fn judge(start: u64, input: &Input) -> Judged {
    let look = Look::new(input);
    let mut parts: Vec<(u64, &[u8])> = look.all().collect();
    parts.sort_by_key(|p| p.0);
    let (mut at, mut stack, mut ops, mut values) = (start, Stack::default(), 0, 0);
    // Up to where it was read. A payload that is passed over is only proven by the opcode behind it.
    let mut read = start;
    let protocol = parts.first().and_then(|p| p.1.get(1)).copied().unwrap_or(5);
    let variant = match parts.first().and_then(|p| p.1.get(1)) {
        Some(2) => "protocol-2",
        Some(3) => "protocol-3",
        Some(4) => "protocol-4",
        _ => "protocol-5",
    };
    let seen = |end, exact, at: u64, evidence| look.is(Seen { start, end, exact, checked: at - start, evidence, variant: Some(variant) });
    loop {
        // The last piece that holds this place; the pieces can overlap.
        let rest = parts.iter().rev().find(|(from, d)| *from <= at && at < from + d.len() as u64).map_or(&[][..], |(from, d)| &d[(at - from) as usize..]);
        match parse_op(rest) {
            // A pickle has no opcode that its protocol does not know.
            Parsed::Op(op) if since(op.code) > protocol => return if ops < SOME { no() } else { seen(None, false, read, vec!["opcodes", "damaged"]) },
            Parsed::Op(op) => {
                // The protocol is only said once. A row of marks would be followed for each of them otherwise.
                if !stack.after(op.code) || (op.code == 0x80 && ops > 0) {
                    return if ops < SOME { no() } else { seen(None, false, read, vec!["opcodes", "damaged"]) };
                }
                ops += 1;
                read = at + op.len as u64;
                // Neither the protocol, a frame, what remembers a value, nor the end.
                values += u64::from(!matches!(op.code, 0x80 | 0x95 | b'q' | b'r' | b'p' | 0x94 | b'.'));
                at = at.saturating_add(op.len as u64).saturating_add(op.skip);
                if op.code == b'.' {
                    // One number or one text between two marks is in many files by chance.
                    let whole = stack.here == 1 && stack.below.is_empty();
                    if values < LEAST || (!whole && ops < SOME) {
                        return no();
                    }
                    if !whole {
                        // A cut one, and a point in what is behind it.
                        return seen(None, false, read, vec!["opcodes", "damaged"]);
                    }
                    return seen(Some(at), true, at, vec!["opcodes", "stop"]);
                }
                if ops == MANY || stack.below.len() > DEEP {
                    return seen(None, false, read, vec!["opcodes"]);
                }
                if at > look.to {
                    // The payload goes on behind the space. With hardly anything before it, its length is any four bytes.
                    return if ops < FEW { no() } else { seen(Some(at), false, read, vec!["opcodes", "cut"]) };
                }
            }
            // Only a line has no length, and one of a name or a number is short.
            Parsed::More(_) if ops < SOME && rest.len() >= LINE => return no(),
            Parsed::More(_) if at + rest.len() as u64 >= look.to => return if ops < 2 { no() } else { seen(None, false, read, vec!["opcodes", "cut"]) },
            Parsed::More(_) if parts.len() == PIECES.len() || (parts.last().is_some_and(|p| p.0 == at)) => return seen(None, false, read, vec!["opcodes"]),
            Parsed::More(_) => {
                let mut ask: Vec<(u64, u64)> = parts.iter().map(|(from, d)| (*from, d.len() as u64)).collect();
                ask.push((at, PIECES[parts.len()]));
                return look.read(&ask);
            }
            Parsed::Bad(_) => return if ops < SOME { no() } else { seen(None, false, read, vec!["opcodes", "damaged"]) },
        }
    }
}

/// The first protocol that has an opcode, as far as it is above 2.
fn since(code: u8) -> u8 {
    match code {
        b'B' | b'C' => 3,
        0x8c..=0x95 => 4,
        0x96..=0x98 => 5,
        _ => 2,
    }
}

/// How many things are on the stack, from the last mark on, and below each mark before it.
#[derive(Default)]
struct Stack {
    here: u64,
    below: Vec<u64>,
}

impl Stack {
    /// Take all from the mark on, which needs `need` things below it, and leave `leave` more.
    fn to_mark(&mut self, need: u64, leave: u64) -> bool {
        let Some(below) = self.below.pop() else { return false };
        self.here = below + leave;
        below >= need
    }

    /// What an opcode takes and leaves; false if it needs more than there is.
    fn after(&mut self, code: u8) -> bool {
        let (take, leave) = match code {
            0x80 | 0x95 => (0, 0),
            b'(' => {
                self.below.push(core::mem::take(&mut self.here));
                return true;
            }
            b'1' => return self.to_mark(0, 0),
            b't' | b'l' | b'd' | b'o' | b'i' | 0x91 => return self.to_mark(0, 1),
            b'e' | b'u' | 0x90 => return self.to_mark(1, 0),
            b'0' => {
                // Without anything above it, it takes the mark.
                if self.here == 0 {
                    return self.to_mark(0, 0);
                }
                (1, 0)
            }
            b'2' => (1, 2),
            b'Q' | b'p' | b'q' | b'r' | 0x94 | 0x98 | 0x85 | b'.' => (1, 1),
            b'a' | b'b' | b'R' | 0x81 | 0x86 | 0x93 => (2, 1),
            b's' | 0x87 | 0x92 => (3, 1),
            _ => (0, 1),
        };
        if self.here < take {
            return false;
        }
        self.here = self.here - take + leave;
        true
    }
}
