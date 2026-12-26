//! Messages in protobuf's text format (`.pbtxt`, `.prototxt`): the same tree as for the binary form, so what reads one reads the other.
//!
//! With a schema, fields have its types: numbers, enums as their numbers, repeated fields in one member. Without one every field is a member
//! of its own, in the order of the file, whose value is an `object`, an `array`, a `string` (`bytes` if it is not UTF-8), an `int`, a `float` or
//! an `identifier`: `true`, `inf` and the names of enums cannot be told apart. The span of a value is its text.
//!
//! Text cannot be skipped: a mistake ends the message there, and what was read is kept.

use crate::cur::{Cur, Stop, bad};
use crate::*;
use alloc::string::String;
use pparse_protodesc::Message;

/// The decoded bytes of one string; a longer one has a span and no value.
const KEEP: usize = 1 << 20;
const BOM: &[u8] = b"\xef\xbb\xbf";
/// How much of a file its probe looks at.
const PROBE: usize = 4096;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    /// Before a field, or the end of the message.
    Field,
    /// After its name.
    Colon,
    Value,
    /// Inside a string, or between two parts of it.
    Str,
    /// After a value.
    After,
}

/// What the message format does not have: the frames of a text are parallel to those of [`Msg`].
#[derive(Clone, Copy, Default)]
struct Level {
    /// What ends it: 0 for the file, `]` for a list without a schema.
    close: u8,
    /// The field whose list, in brackets, is being read.
    list: u32,
    /// The list has values (1), or messages (2).
    mode: u8,
}

pub struct Text {
    msg: Msg,
    levels: Vec<Level>,
    phase: Phase,
    comment: bool,
    /// The field: its name, its number if the schema has it.
    name: Vec<u8>,
    number: u32,
    colon: bool,
    /// Nothing but a value can follow: there was a comma.
    comma: bool,
    minus: bool,
    /// Where the value begins.
    start: u64,
    /// The string: the quote it is inside of or 0, where its last part ended, and its bytes.
    quote: u8,
    last: u64,
    long: bool,
    buf: Vec<u8>,
}

/// A number or a name.
enum Token<'a> {
    Name(&'a str),
    Int(u128),
    Float(&'a str),
}

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

fn atom(b: &[u8]) -> usize {
    b.iter().take_while(|c| word(**c) || matches!(c, b'.' | b'+' | b'-')).count()
}

fn identifier(b: &[u8]) -> bool {
    b.first().is_some_and(|c| !c.is_ascii_digit()) && b.iter().all(|c| word(*c))
}

fn token(b: &[u8]) -> Option<Token<'_>> {
    let s = core::str::from_utf8(b).ok()?;
    if identifier(b) {
        return Some(Token::Name(s));
    }
    let integer = |digits: &str, base| digits.bytes().all(|c| c.is_ascii_hexdigit()).then(|| u128::from_str_radix(digits, base).ok()).flatten().map(Token::Int);
    match b {
        [b'0', b'x' | b'X', ..] => return integer(&s[2..], 16),
        [b'0', b'0'..=b'9', ..] => return integer(&s[1..], 8),
        [b'0'..=b'9', ..] if b.iter().all(u8::is_ascii_digit) => {
            if let Some(n) = integer(s, 10) {
                return Some(n);
            }
        }
        [b'0'..=b'9' | b'.', ..] => {}
        _ => return None,
    }
    let digits = s.strip_suffix(['f', 'F']).unwrap_or(s);
    digits.parse::<f64>().ok().map(|_| Token::Float(digits))
}

fn token_of(b: &[u8]) -> bool {
    token(b).is_some()
}

/// The number as the binary form has it; `None` if a field of this type cannot have the value.
fn convert(schema: &Schema, field: &Field, token: &Token, minus: bool) -> Option<u64> {
    let special = |s: &str| if s.eq_ignore_ascii_case("nan") { Some("nan") } else { ["inf", "infinity"].iter().any(|n| s.eq_ignore_ascii_case(n)).then_some("inf") };
    let sign = |negative: u64| if minus { negative } else { 0 };
    let int = || match token {
        Token::Int(n) => i128::try_from(*n).ok().map(|n| if minus { -n } else { n }),
        _ => None,
    };
    let zigzag = |n: i64| (n << 1 ^ n >> 63) as u64;
    match field.kind {
        Type::Double => Some(sign(1 << 63) | match token {
            Token::Int(n) => (*n as f64).to_bits(),
            Token::Float(s) => s.parse::<f64>().ok()?.to_bits(),
            Token::Name(s) => special(s)?.parse::<f64>().ok()?.to_bits(),
        }),
        Type::Float => Some(sign(1 << 31) | match token {
            Token::Int(n) => (*n as f32).to_bits(),
            Token::Float(s) => s.parse::<f32>().ok()?.to_bits(),
            Token::Name(s) => special(s)?.parse::<f32>().ok()?.to_bits(),
        } as u64),
        Type::Bool => match token {
            Token::Name("true" | "True" | "t") | Token::Int(1) if !minus => Some(1),
            Token::Name("false" | "False" | "f") | Token::Int(0) => Some(0),
            _ => None,
        },
        Type::Enum => match token {
            Token::Name(name) if !minus => {
                let found = schema.enums.iter().find(|e| e.name == field.type_name)?.values.iter().find(|v| v.0 == *name)?;
                Some(found.1 as i64 as u64)
            }
            _ => i32::try_from(int()?).ok().map(|n| n as i64 as u64),
        },
        Type::Int32 | Type::Sfixed32 => i32::try_from(int()?).ok().map(|n| n as i64 as u64),
        Type::Sint32 => i32::try_from(int()?).ok().map(|n| zigzag(n as i64)),
        Type::Int64 | Type::Sfixed64 => i64::try_from(int()?).ok().map(|n| n as u64),
        Type::Sint64 => i64::try_from(int()?).ok().map(zigzag),
        Type::Uint32 | Type::Fixed32 => u32::try_from(int()?).ok().map(u64::from),
        Type::Uint64 | Type::Fixed64 => u64::try_from(int()?).ok(),
        _ => None,
    }
}

/// The name of an extension or a type in brackets, without the blanks and comments in it, and how long it is in the file. `None`: it goes on.
fn bracketed(b: &[u8]) -> Result<Option<(Vec<u8>, usize)>, Stop> {
    let mut name = vec![b'['];
    let mut i = 1;
    loop {
        match b.get(i) {
            None => return Ok(None),
            Some(b' ' | b'\t'..=b'\r') => i += 1,
            Some(b'#') => match b[i..].iter().position(|c| *c == b'\n') {
                Some(n) => i += n,
                None => return Ok(None),
            },
            Some(b']') => break,
            Some(c) if c.is_ascii_graphic() => {
                name.push(*c);
                i += 1;
            }
            Some(_) => return bad("a name in brackets has a wrong character"),
        }
    }
    let last = name[1..].rsplit(|c| *c == b'/').next().unwrap_or(&[]);
    if name.get(1) == Some(&b'/') || !last.split(|c| *c == b'.').all(identifier) {
        return bad("a name in brackets is not the name of a type or of an extension");
    }
    name.push(b']');
    Ok(Some((name, i + 1)))
}

fn field<'s>(m: &'s Message, name: &[u8]) -> Option<&'s Field> {
    // A group has the name of its type.
    m.fields.iter().find(|f| f.name.as_bytes() == name || (f.kind == Type::Group && f.type_name.rsplit('.').next().is_some_and(|n| n.as_bytes() == name)))
}

/// The end of the file ends a message only outside of all others.
fn ends<T>(c: &Cur) -> Result<T, Stop> {
    Err(if c.rest().len() as u64 == c.end - c.at { Stop::Cut } else { Stop::More })
}

/// Skips blanks and comments; the byte that follows, 0 at the end of the file.
fn blanks(c: &mut Cur, comment: &mut bool) -> Result<u8, Stop> {
    loop {
        let b = c.rest();
        let n = if *comment { b.iter().position(|c| *c == b'\n') } else { b.iter().position(|c| !matches!(c, b' ' | b'\t'..=b'\r')) };
        let Some(n) = n else {
            c.at += b.len() as u64;
            return if c.at == c.end { Ok(0) } else { Err(Stop::More) };
        };
        c.at += n as u64;
        match (b[n], *comment) {
            (_, true) => *comment = false,
            (b'#', _) => *comment = true,
            (0, _) => return bad("there is a zero byte in the text"),
            (other, _) => return Ok(other),
        }
    }
}

/// Text or binary? The first bytes of a message, `whole` if there are no more. No text has control characters, which the lengths in short
/// messages are, and the name of a field is followed by a colon or a bracket.
pub fn is_text(b: &[u8], whole: bool) -> bool {
    let b = &b[..b.len().min(PROBE)];
    if b.iter().any(|c| *c < 32 && !(9..14).contains(c)) {
        return false;
    }
    let mut c = Cur { data: b.strip_prefix(BOM).unwrap_or(b), base: 0, at: 0, end: u64::MAX };
    if whole {
        c.end = c.data.len() as u64;
    }
    let mut comment = false;
    let Ok(first) = blanks(&mut c, &mut comment) else { return comment };
    if first == 0 {
        return b.contains(&b'#');
    }
    if first == b'[' {
        match bracketed(c.rest()) {
            Ok(Some((_, n))) => c.at += n as u64,
            Ok(None) => return whole,
            _ => return false,
        }
    } else {
        let n = atom(c.rest());
        if !identifier(&c.rest()[..n]) {
            return false;
        }
        c.at += n as u64;
    }
    // A text can be cut before that.
    matches!(blanks(&mut c, &mut comment), Ok(0 | b':' | b'{' | b'<' | b'['))
}

/// Do the fields at the start of a text belong to the schema? Another version of the format may have some that the schema does not.
pub fn fits(schema: &Schema, root: usize, b: &[u8]) -> bool {
    let b = &b[..b.len().min(PROBE)];
    let b = b.strip_prefix(BOM).unwrap_or(b);
    let mut c = Cur { data: b, base: 0, at: 0, end: b.len() as u64 };
    let (mut stack, mut comment) = (vec![Some(root)], false);
    let mut name: &[u8] = &[];
    let (mut known, mut unknown, mut top) = (0, 0, 0);
    while let Ok(first) = blanks(&mut c, &mut comment) {
        let b = c.rest();
        c.at += match first {
            0 => break,
            b'"' | b'\'' => {
                let mut i = 1;
                while b.get(i).is_some_and(|c| *c != first) {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                (i + 1).min(b.len()) as u64
            }
            b'{' | b'<' => {
                let inner = stack.last().copied().flatten().and_then(|m| field(&schema.messages[m], name)).and_then(|f| f.message);
                stack.push(inner);
                1
            }
            b'}' | b'>' => {
                stack.pop();
                1
            }
            c if word(c) => {
                let n = atom(b).max(1);
                let next = b[n..].iter().find(|c| !c.is_ascii_whitespace());
                // A value is followed by neither.
                if matches!(next, Some(b':' | b'{' | b'<')) {
                    name = &b[..n];
                    if let Some(Some(m)) = stack.last() {
                        let here = field(&schema.messages[*m], name).is_some();
                        if stack.len() == 1 {
                            if !here {
                                return false;
                            }
                            top += 1;
                        } else if stack.len() == 2 {
                            *(if here { &mut known } else { &mut unknown }) += 1;
                        }
                    }
                }
                n as u64
            }
            _ => 1,
        };
        if stack.is_empty() {
            return false;
        }
    }
    top > 0 && known >= unknown * 3
}

impl Text {
    /// For the message of a file that is text.
    pub fn new(mut msg: Msg, data: &[u8]) -> Text {
        if data.starts_with(BOM) {
            msg.pos += BOM.len() as u64;
        }
        Text {
            msg,
            levels: vec![Level::default()],
            phase: Phase::Field,
            comment: false,
            name: Vec::new(),
            number: 0,
            colon: false,
            comma: false,
            minus: false,
            start: 0,
            quote: 0,
            last: 0,
            long: false,
            buf: Vec::new(),
        }
    }

    pub fn decode(v: &Value, span: Span) -> Option<Text> {
        let mut r = StateReader::new(v, "text")?;
        let St::Msg(msg) = St::decode(r.list_value()?, span)? else { return None };
        let mut t = Text::new(msg, &[]);
        t.levels = from_words(&r.chunks()?).chunks_exact(3).map(|w| Level { close: w[0] as u8, list: w[1] as u32, mode: w[2] as u8 }).collect();
        t.phase = *[Phase::Field, Phase::Colon, Phase::Value, Phase::Str, Phase::After].get(r.u64()? as usize)?;
        let flags = r.u64()?;
        [t.comment, t.colon, t.comma, t.minus, t.long] = [1, 2, 4, 8, 16].map(|b| flags & b != 0);
        (t.number, t.start, t.quote, t.last) = (r.u64()? as u32, r.u64()?, r.u64()? as u8, r.u64()?);
        (t.name, t.buf) = (r.chunks()?, r.chunks()?);
        (t.levels.len() == t.msg.frames.len()).then_some(t)
    }

    pub fn encode(&self, pool: &mut Pool) -> PV {
        let msg = self.msg.encode(pool);
        let levels: Vec<u64> = self.levels.iter().flat_map(|l| [l.close as u64, l.list as u64, l.mode as u64]).collect();
        let levels = pool.chunks(&words(&levels));
        let flags = [self.comment, self.colon, self.comma, self.minus, self.long].iter().rev().fold(0, |n, b| n << 1 | *b as u64);
        let mut out = vec![PV::Str("text"), msg, levels];
        out.extend([self.phase as u64, flags, self.number as u64, self.start, self.quote as u64, self.last].map(PV::int));
        out.extend([pool.chunks(&self.name), pool.chunks(&self.buf)]);
        PV::List(out)
    }

    fn level(&mut self) -> &mut Level {
        let last = self.levels.len() - 1;
        &mut self.levels[last]
    }

    fn in_list(&mut self) -> bool {
        let l = self.level();
        l.list != 0 || l.close == b']'
    }

    /// The field that the value is for, if the schema has it.
    fn field<'s>(&self, step: &Step<'s>) -> Option<&'s Field> {
        let msg = self.msg.frames.last()?.msg.checked_sub(1)?;
        step.schema.messages.get(msg as usize)?.field(self.number)
    }

    /// Where the value goes. Without a schema, or if the value does not have the type of the field, each has a member of its own.
    fn spot(&mut self, cx: &mut Cx, fd: Option<&Field>) -> Spot {
        if self.level().close == b']' {
            let parent = self.msg.node(cx);
            let f = self.msg.top();
            f.members += 1;
            return Spot { parent, member: DIRECT, item: Some(f.members - 1) };
        }
        if let Some(f) = fd.filter(|f| f.repeated) {
            return self.msg.array(cx, f.number, &f.name);
        }
        let name = cx.pool.text(&self.name);
        let (parent, member) = self.msg.member(cx, name);
        Spot { parent, member, item: None }
    }

    /// A value of the schema's type or a free one, with an error if the schema has another type.
    fn put(&mut self, cx: &mut Cx, step: &Step, fd: Option<&Field>, end: u64, (kind, value): (&'static str, PV)) {
        let other = fd.is_none() && self.number != 0;
        self.msg.flush(cx, step);
        let spot = self.spot(cx, fd);
        let node = add(cx, spot.parent, kind, Some(step.span(self.start, end - self.start)), value);
        if other {
            error(cx, node, ErrorCode::Malformed, "the value does not have the type of the field");
        }
    }

    fn advance_field(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur) -> Result<Option<Flow>, Stop> {
        let first = blanks(c, &mut self.comment)?;
        let close = self.level().close;
        if first == close {
            if close == 0 {
                self.msg.flush(cx, step);
                return Ok(Some(Flow::Done(c.end - self.msg.top().start)));
            }
            self.pop(cx, step, c);
            return Ok(None);
        }
        if first == 0 {
            return Err(Stop::Cut);
        }
        let b = c.rest();
        let used = if first == b'[' {
            let Some((name, used)) = bracketed(b)? else { return ends(c) };
            self.name = name;
            used
        } else {
            let n = atom(b);
            if !identifier(&b[..n]) {
                return bad("there is no field where one is expected");
            }
            if n == b.len() {
                return ends(c);
            }
            self.name = b[..n].to_vec();
            n
        };
        c.at += used as u64;
        let known = self.msg.top().msg.checked_sub(1).and_then(|m| step.schema.messages.get(m as usize)).and_then(|m| field(m, &self.name));
        self.number = known.map_or(0, |f| f.number);
        if let Some(f) = known {
            self.name = f.name.as_bytes().to_vec();
        }
        (self.phase, self.colon) = (Phase::Colon, false);
        Ok(None)
    }

    fn pop(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur) {
        c.at += 1;
        self.msg.pop(cx, step, c.at);
        self.levels.pop();
        self.phase = Phase::After;
    }

    fn close_list(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur) {
        if self.level().list != 0 {
            c.at += 1;
            self.level().list = 0;
            self.phase = Phase::After;
        } else {
            self.pop(cx, step, c);
        }
    }

    fn push(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur, spot: Spot, msg: u64, close: u8, kind: &'static str) {
        self.msg.push(cx, spot, Frame::new(msg, c.at, c.end, Limit::File), step.span(c.at, c.end - c.at), kind);
        self.levels.push(Level { close, ..Level::default() });
        c.at += 1;
    }

    fn advance_value(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur) -> Result<(), Stop> {
        let first = blanks(c, &mut self.comment)?;
        if first == 0 {
            return Err(Stop::Cut);
        }
        let list = self.in_list();
        if first == b']' && list && !self.comma && !self.minus {
            self.close_list(cx, step, c);
            return Ok(());
        }
        let message = matches!(first, b'{' | b'<');
        if self.minus && matches!(first, b'{' | b'<' | b'[' | b'"' | b'\'' | b'-') {
            return bad("a minus is not followed by a number");
        }
        if list {
            let mode = 1 + message as u8;
            if first == b'[' {
                return bad("there is a list in a list");
            }
            if self.level().mode == 3 - mode {
                return bad("a list has both messages and other values");
            }
            self.level().mode = mode;
        } else if !message && self.name.contains(&b'/') {
            return bad("the value of a type in brackets is not a message");
        } else if !message && !self.colon && first != b'[' {
            return bad("there is no colon before a value");
        }
        let fd = self.field(step);
        if (message || first == b'[') && self.levels.len() as u64 >= MAX_DEPTH {
            return Err(Stop::Fail(ErrorCode::Limit, "messages are nested more than 100 deep"));
        }
        if message {
            let close = if first == b'{' { b'}' } else { b'>' };
            let known = fd.filter(|f| f.message.is_some());
            self.msg.flush(cx, step);
            let spot = self.spot(cx, known);
            // The message of an `Any` has the name of its type.
            let named = || {
                let name = self.name.strip_suffix(b"]").filter(|_| !list).filter(|n| n.contains(&b'/'))?.rsplit(|c| *c == b'/').next()?;
                step.schema.messages.iter().position(|m| m.name.as_bytes().strip_prefix(b".") == Some(name))
            };
            let msg = known.and_then(|f| f.message).or_else(named).map_or(0, |m| m as u64 + 1);
            let other = known.is_none() && self.number != 0;
            self.push(cx, step, c, spot, msg, close, "object");
            if other {
                let node = self.msg.node(cx);
                error(cx, node, ErrorCode::Malformed, "the value does not have the type of the field");
            }
            self.phase = Phase::Field;
            return Ok(());
        }
        self.comma = false;
        if first == b'[' {
            // Only messages can be in a list without a colon.
            let mode = if self.colon { 0 } else { 2 };
            if let Some(f) = fd.filter(|f| f.repeated) {
                *self.level() = Level { list: f.number, mode, ..*self.level() };
                c.at += 1;
                return Ok(());
            }
            self.msg.flush(cx, step);
            let spot = self.spot(cx, None);
            self.push(cx, step, c, spot, 0, b']', "array");
            self.level().mode = mode;
            self.number = 0;
            return Ok(());
        }
        if !self.minus {
            self.start = c.at;
        }
        if first == b'-' {
            self.minus = true;
            c.at += 1;
            return Ok(());
        }
        if matches!(first, b'"' | b'\'') {
            (self.phase, self.quote, self.long) = (Phase::Str, first, false);
            self.buf.clear();
            c.at += 1;
            return Ok(());
        }
        let b = c.rest();
        let n = atom(b);
        let all = n as u64 == c.end - c.at;
        if n == b.len() && !all {
            return Err(Stop::More);
        }
        let Some(token) = token(&b[..n]) else {
            // Would it be a number with one more digit?
            let more: Vec<u8> = b[..n].iter().copied().chain([b'0']).collect();
            return if all && n > 0 && token_of(&more) { Err(Stop::Cut) } else { bad("a value is not a number, a name or a string") };
        };
        // Only the last value of the file can end with it.
        if all && (list || self.levels.len() > 1) {
            return Err(Stop::Cut);
        }
        c.at += n as u64;
        let minus = core::mem::take(&mut self.minus);
        self.phase = Phase::After;
        let raw = fd.filter(|f| f.kind.packs()).and_then(|f| Some((f, convert(step.schema, f, &token, minus)?)));
        if let Some((f, raw)) = raw {
            if !f.repeated {
                self.put(cx, step, fd, c.at, number(f.kind, raw));
                return Ok(());
            }
            if self.msg.top().run.as_ref().is_some_and(|r| r.number != f.number) {
                self.msg.flush(cx, step);
            }
            let start = self.start;
            let run = self.msg.top().run.get_or_insert_with(|| Run { number: f.number, start, end: start, count: 0, values: Vec::new() });
            if run.count < KEEP_SINGLE {
                run.values.push(raw);
            }
            run.count += 1;
            return Ok(());
        }
        let negative = |s: &str| {
            let mut out = String::from("-");
            out.push_str(s);
            out
        };
        let value = match token {
            Token::Name(s) if minus => ("identifier", cx.pool.text(negative(s).as_bytes())),
            Token::Name(s) => ("identifier", cx.pool.text(s.as_bytes())),
            Token::Int(n) => match i128::try_from(n).ok().filter(|n| *n <= u64::MAX as i128) {
                Some(n) => ("int", PV::Int(if minus { -n } else { n })),
                None => ("float", PV::Float64((n as f64).to_bits() | (minus as u64) << 63)),
            },
            Token::Float(s) => ("float", PV::Float64(s.parse::<f64>().unwrap_or(f64::NAN).to_bits() | (minus as u64) << 63)),
        };
        self.put(cx, step, None, c.at, value);
        Ok(())
    }

    fn bytes(&mut self, b: &[u8]) {
        self.long |= self.buf.len() + b.len() > KEEP;
        if self.long {
            self.buf = Vec::new();
        } else {
            self.buf.extend_from_slice(b);
        }
    }

    fn advance_string(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur) -> Result<(), Stop> {
        if self.quote == 0 {
            // More parts can follow.
            let first = blanks(c, &mut self.comment)?;
            if matches!(first, b'"' | b'\'') {
                self.quote = first;
                c.at += 1;
                return Ok(());
            }
            if first == 0 && (self.levels.len() > 1 || self.in_list()) {
                return Err(Stop::Cut);
            }
            self.phase = Phase::After;
            let fd = self.field(step).filter(|f| matches!(f.kind, Type::String | Type::Bytes));
            let text = match fd {
                Some(f) => f.kind == Type::String,
                None => core::str::from_utf8(&self.buf).is_ok(),
            };
            let buf = core::mem::take(&mut self.buf);
            let value = match (self.long, text) {
                (true, _) => PV::Null,
                (_, true) => cx.pool.text(&buf),
                (_, false) => cx.pool.bytes(&buf),
            };
            let last = self.last;
            self.put(cx, step, fd, last, (if text { "string" } else { "bytes" }, value));
            return Ok(());
        }
        let b = c.rest();
        let plain = b.iter().take_while(|c| **c != self.quote && !matches!(c, b'\\' | b'\n' | 0)).count();
        self.bytes(&b[..plain]);
        c.at += plain as u64;
        match &b[plain..] {
            [] => return ends(c),
            [b'\n' | 0, ..] => return bad("a string has no end on its line"),
            [q, ..] if *q == self.quote => {
                self.quote = 0;
                c.at += 1;
                self.last = c.at;
            }
            escape => {
                let whole = escape.len() as u64 == c.end - c.at;
                let digits = |from: usize, most: usize, base: u32| escape[from.min(escape.len())..].iter().take(most).take_while(|c| (**c as char).is_digit(base)).count();
                let value = |from: usize, n: usize, base| core::str::from_utf8(&escape[from..from + n]).ok().and_then(|s| u32::from_str_radix(s, base).ok()).unwrap_or(u32::MAX);
                // The longest escape has 10 bytes; one before the end of a window may go on.
                if escape.len() < 10 && !whole {
                    return Err(Stop::More);
                }
                let Some(kind) = escape.get(1) else { return Err(Stop::Cut) };
                let simple = b"abfnrtv?\\'\"".iter().position(|c| c == kind);
                let used = if let Some(i) = simple {
                    self.bytes(&b"\x07\x08\x0c\n\r\t\x0b?\\'\""[i..=i]);
                    2
                } else {
                    let (from, most, base, exact) = match kind {
                        b'0'..=b'7' => (1, 3, 8, false),
                        b'x' | b'X' => (2, 2, 16, false),
                        b'u' => (2, 4, 16, true),
                        b'U' => (2, 8, 16, true),
                        _ => return bad("a string has an unknown escape"),
                    };
                    let n = digits(from, most, base);
                    if whole && from + n == escape.len() {
                        return Err(Stop::Cut);
                    }
                    if n == 0 || (exact && n != most) {
                        return bad("an escape in a string has too few digits");
                    }
                    let v = value(from, n, base);
                    if exact {
                        let Some(ch) = char::from_u32(v) else { return bad("an escape in a string is not a character") };
                        self.bytes(ch.encode_utf8(&mut [0; 4]).as_bytes());
                    } else {
                        let Ok(v) = u8::try_from(v) else { return bad("an escape in a string is larger than a byte") };
                        self.bytes(&[v]);
                    }
                    from + n
                };
                c.at += used as u64;
            }
        }
        Ok(())
    }

    fn token(&mut self, cx: &mut Cx, step: &Step, c: &mut Cur) -> Result<Option<Flow>, Stop> {
        match self.phase {
            Phase::Field => return self.advance_field(cx, step, c),
            Phase::Colon => {
                match blanks(c, &mut self.comment)? {
                    0 => return Err(Stop::Cut),
                    b':' => {
                        self.colon = true;
                        c.at += 1;
                    }
                    _ => {}
                }
                (self.phase, self.comma, self.minus) = (Phase::Value, false, false);
            }
            Phase::Value => self.advance_value(cx, step, c)?,
            Phase::Str => self.advance_string(cx, step, c)?,
            Phase::After => {
                let first = blanks(c, &mut self.comment)?;
                if !self.in_list() {
                    if matches!(first, b',' | b';') {
                        c.at += 1;
                    }
                    self.phase = Phase::Field;
                    return Ok(None);
                }
                match first {
                    0 => return Err(Stop::Cut),
                    b']' => self.close_list(cx, step, c),
                    b',' => {
                        c.at += 1;
                        (self.phase, self.comma, self.minus) = (Phase::Value, true, false);
                        // The values of a list are for the field that the list is for.
                        self.number = self.level().list;
                        if let Some(f) = self.field(step) {
                            self.name = f.name.as_bytes().to_vec();
                        }
                    }
                    _ => return bad("the values of a list are not separated by a comma"),
                }
            }
        }
        Ok(None)
    }

    pub fn advance(&mut self, cx: &mut Cx, schema: &Schema, input: &Input) -> Flow {
        let step = Step { schema, source: input.span.source };
        self.msg.forget();
        let end = input.span.offset + input.span.length;
        let w = match Window::of(input, self.msg.pos, end) {
            Ok(w) => w,
            Err(()) => return ask(input, self.msg.pos, self.msg.win, end),
        };
        for _ in 0..input.budget.substeps.clamp(1, FIELDS_PER_STEP) {
            let mut c = Cur { data: w.data, base: w.base, at: self.msg.pos, end: w.end.max(self.msg.pos) };
            let done = self.token(cx, &step, &mut c);
            // What was read is behind, whatever ended the reading.
            let moved = core::mem::replace(&mut self.msg.pos, c.at) != c.at;
            match done {
                Ok(None) => {}
                Ok(Some(flow)) => return flow,
                Err(Stop::More) => {
                    // A name or a number that does not fit a large window is none.
                    if !moved && self.msg.pos == w.base && w.data.len() as u64 >= MAX_WINDOW {
                        self.msg.flush(cx, &step);
                        return Flow::Fail(ErrorCode::Limit, "a name or a number is longer than 128 KiB");
                    }
                    self.msg.win = grown(self.msg.win, self.msg.pos == w.base);
                    return ask(input, self.msg.pos, self.msg.win, end);
                }
                Err(Stop::Cut) => return self.msg.cut(cx, &step),
                Err(Stop::Fail(code, message)) => {
                    self.msg.flush(cx, &step);
                    return Flow::Fail(code, message);
                }
            }
        }
        Flow::Again
    }
}
