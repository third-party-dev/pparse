//! A codec plugin around a [`Decoder`]: it asks for input, limits what a step makes, emits, and keeps the state live, so a
//! window of megabytes is not copied between steps.
//!
//! The fixed state (the params of `derive`) is a map. `name` is for the host, `checkpoint` is how much output there is at least
//! between two checkpoints (0 for none), and the rest is for the decoder.

use crate::sessions::Sessions;
use alloc::vec;
use alloc::vec::Vec;
use pparse_cbor::Value;
use pparse_codec::{Decoder, Error, Fault, Next, Out, Reader, put, put_bytes};
use pparse_msg::*;

const IN_CHUNK: u64 = 1 << 18;
const OUT_CHUNK: usize = 1 << 20;
const SPACING: u64 = 1 << 20;

/// Makes the decoder from the parameters; the key and value of each one that is not the harness's own.
pub trait Make: Decoder {
    /// Raised when the codec answers something else for the same bytes.
    const VERSION: &'static str = "0.1.0";

    fn make(params: &[(Value, Value)]) -> Result<Self, &'static str>;
    /// The bytes of the inputs after the first, whole, before anything is decoded. Only for a codec whose manifest says that it
    /// takes several (`codec_plugin!` with a number).
    fn inputs(&mut self, _more: Vec<Vec<u8>>) -> Result<(), &'static str> {
        Ok(())
    }
}

/// The parameters with these names, in this order, if they are there and nothing else is. A map has its keys in any order.
pub fn named<'p, 'v, const N: usize>(params: &'p [(Value<'v>, Value<'v>)], names: [&str; N]) -> Option<[&'p Value<'v>; N]> {
    let get = |name| params.iter().find(|(k, _)| *k == Value::Text(name)).map(|(_, v)| v);
    let found = names.map(get);
    (params.len() == N && found.iter().all(|v| v.is_some())).then(|| found.map(|v| v.unwrap_or(&Value::Null)))
}

struct Session<D> {
    dec: D,
    out: Out,
    /// Input that was read and not used.
    held: Vec<u8>,
    /// The input offset behind it.
    next: u64,
    /// How much input the decoder needs to go on.
    want: usize,
    /// Output since the last checkpoint.
    since: u64,
    /// The input ended before its span did.
    short: bool,
    /// The inputs after the first, as far as they are read; None when the decoder has them. They are not in a saved state (they are
    /// read again), but for a part that was read before all of them were there.
    more: Option<Vec<Vec<u8>>>,
}

/// One step's output, and the states of the streams that are being decoded.
pub struct Codec<D> {
    dec: Option<D>,
    spacing: u64,
    sessions: Sessions<Session<D>>,
    data: Vec<u8>,
    state: Vec<u8>,
}

fn code(f: Fault) -> ErrorCode {
    match f {
        Fault::Truncated => ErrorCode::Truncated,
        Fault::Malformed => ErrorCode::Malformed,
        Fault::Unsupported => ErrorCode::Unsupported,
        Fault::Limit => ErrorCode::Limit,
    }
}

fn step_error<'a>((f, message): Error) -> StepError<'a> {
    StepError { code: code(f), message }
}

const VERSION: u8 = 2;
/// The requests for the other inputs count from here.
const R_MORE: u64 = 2;

impl<D: Decoder + Clone> Session<D> {
    fn save(&self) -> Vec<u8> {
        let mut w = vec![VERSION];
        put(&mut w, self.next);
        put(&mut w, self.want as u64);
        put(&mut w, self.since);
        put(&mut w, self.short.into());
        let more = self.more.as_deref().unwrap_or(&[]);
        put(&mut w, more.len() as u64);
        for m in more {
            put_bytes(&mut w, m);
        }
        put_bytes(&mut w, &self.held);
        self.out.save(&mut w);
        self.dec.save(&mut w);
        w
    }

    fn load(mut dec: D, b: &[u8]) -> Option<Self> {
        let mut r = Reader::new(b);
        if r.u8()? != VERSION {
            return None;
        }
        let (next, want, since, short) = (r.u64()?, r.size()?, r.u64()?, r.u64()? == 1);
        let mut more = Vec::new();
        for _ in 0..r.u64()? {
            more.push(r.bytes()?.to_vec());
        }
        let held = r.bytes()?.to_vec();
        let out = Out::load(&mut r)?;
        dec.load(&mut r)?;
        Some(Session { dec, out, held, next, want, since, short, more: Some(more) })
    }
}

impl<D: Decoder + Clone> Default for Codec<D> {
    fn default() -> Self {
        Codec { dec: None, spacing: SPACING, sessions: Sessions::default(), data: Vec::new(), state: Vec::new() }
    }
}

impl<D: Make + Clone> Codec<D> {
    /// For [`crate::Plugin::fixed`].
    pub fn fixed(&mut self, value: &Value<'_>) -> Result<(), StepError<'static>> {
        let bad = |message| StepError { code: ErrorCode::Unsupported, message };
        let mut rest = Vec::new();
        match value {
            Value::Null => {}
            Value::Map(m) => {
                for (k, v) in m {
                    match (k, v) {
                        (Value::Text("name"), Value::Text(_)) => {}
                        (Value::Text("checkpoint"), Value::Int(n)) if u64::try_from(*n).is_ok() => self.spacing = *n as u64,
                        _ => rest.push((k.clone(), v.clone())),
                    }
                }
            }
            _ => return Err(bad("the parameters of a codec are a map")),
        }
        self.dec = Some(D::make(&rest).map_err(bad)?);
        Ok(())
    }

    /// For [`crate::Plugin::step`].
    pub fn step<'a>(&'a mut self, input: &Input) -> Output<'a> {
        self.data.clear();
        // It can have a dictionary of 64 MiB, and the next step has copied it by now.
        self.state = Vec::new();
        let fail = |e| Output { live: false, state: Value::Null, ops: vec![], requests: vec![], status: Status::Failed(e) };
        let lost = StepError { code: ErrorCode::Internal, message: "unknown state" };
        let span_end = input.span.offset + input.span.length;
        let session = if input.live {
            self.sessions.take(input)
        } else {
            let Some(dec) = self.dec.clone() else { return fail(lost) };
            match &input.state {
                Value::Null => Some(Session { dec, out: Out::new(), held: Vec::new(), next: input.span.offset, want: 1, since: 0, short: false, more: Some(Vec::new()) }),
                Value::Bytes(b) => Session::load(dec, b),
                _ => None,
            }
        };
        let Some(mut s) = session else { return fail(lost) };
        if input.save {
            if input.budget.bytes == 0 {
                // Nobody reads it: the host only wants it gone.
                return Output { live: false, state: Value::Null, ops: vec![], requests: vec![], status: Status::Again };
            }
            self.state = s.save();
            return Output { live: false, state: Value::Bytes(&self.state), ops: vec![], requests: vec![], status: Status::Again };
        }
        // The input ends where the span does, or where the source does before that.
        for w in &input.windows {
            let cut = (w.data.len() as u64) < w.range.length;
            if w.request < R_MORE {
                if w.range.offset != s.next {
                    return fail(lost);
                }
                s.held.extend_from_slice(w.data);
                s.next += w.data.len() as u64;
                s.short |= cut;
                continue;
            }
            let i = (w.request - R_MORE) as usize;
            let (Some(more), Some(span)) = (&mut s.more, input.inputs.get(i)) else { return fail(lost) };
            more.resize(more.len().max(input.inputs.len()), Vec::new());
            if w.range.offset != span.offset + more[i].len() as u64 {
                return fail(lost);
            }
            if cut {
                return fail(StepError { code: ErrorCode::Truncated, message: "another input of the codec ends before it should" });
            }
            more[i].extend_from_slice(w.data);
        }
        if let Some(more) = &mut s.more {
            more.resize(input.inputs.len(), Vec::new());
            let mut room = input.budget.bytes.max(1);
            let mut requests = Vec::new();
            for (i, (span, have)) in input.inputs.iter().zip(more.iter()).enumerate() {
                let length = (span.length - have.len() as u64).min(room);
                if length > 0 {
                    room -= length;
                    let range = Range { source: span.source, offset: span.offset + have.len() as u64, length };
                    requests.push(Request::Bytes { id: R_MORE + i as u64, ranges: vec![range] });
                }
            }
            if !requests.is_empty() {
                self.sessions.put(input, s);
                return Output { live: true, state: Value::Null, ops: vec![], requests, status: Status::Wait };
            }
            if let Some(more) = s.more.take() {
                if let Err(message) = s.dec.inputs(more) {
                    return fail(StepError { code: ErrorCode::Unsupported, message });
                }
            }
        }
        let last = s.next >= span_end || s.short;
        let mut pos = 0;
        let mut hole = None;
        let mut checkpoint = false;
        // `None` is again.
        let mut end = None;
        while (s.held.len() - pos >= s.want || last) && s.out.fresh() < OUT_CHUNK {
            let before = s.out.fresh();
            match s.dec.decode(&s.held[pos..], last, &mut s.out) {
                Ok((used, next)) => {
                    pos += used;
                    s.want = 1;
                    s.since += (s.out.fresh() - before) as u64;
                    match next {
                        Next::Again => {}
                        Next::Pause => break,
                        Next::More(_) if last => {
                            end = Some(Err((Fault::Truncated, "the input ends before the stream does")));
                            break;
                        }
                        Next::More(n) => s.want = n.max(1),
                        Next::Hole(n, e) => {
                            hole = Some((n, e));
                            s.since += n;
                            break;
                        }
                        Next::Done => {
                            end = Some(Ok(()));
                            break;
                        }
                    }
                }
                Err(e) => {
                    end = Some(Err(e));
                    break;
                }
            }
            if self.spacing > 0 && s.since >= self.spacing && s.dec.boundary() {
                checkpoint = true;
                s.since = 0;
                break;
            }
        }
        s.held.drain(..pos);
        let used_to = s.next - s.held.len() as u64;
        self.data = s.out.take();
        if checkpoint {
            // Nothing before this point is needed: the state is small.
            let w = Session { dec: s.dec.clone(), out: Out::new(), held: Vec::new(), next: used_to, want: 1, since: 0, short: false, more: None };
            self.state = w.save();
        }
        let mut ops = Vec::new();
        if !self.data.is_empty() || checkpoint {
            ops.push(Op::Emit { data: &self.data, checkpoint: checkpoint.then_some((used_to, Value::Bytes(&self.state))) });
        }
        if let Some((length, e)) = hole {
            ops.push(Op::Hole { length, error: step_error(e) });
        }
        let status = match end {
            Some(Ok(())) => Status::Done(used_to - input.span.offset),
            Some(Err(e)) => Status::Failed(step_error(e)),
            None if s.held.len() < s.want && !last => {
                let length = (s.want as u64 - s.held.len() as u64).max(IN_CHUNK).min(input.budget.bytes.max(1)).min(span_end - s.next);
                let range = Range { source: input.span.source, offset: s.next, length };
                self.sessions.put(input, s);
                return Output { live: true, state: Value::Null, ops, requests: vec![Request::Bytes { id: 1, ranges: vec![range] }], status: Status::Wait };
            }
            None => {
                self.sessions.put(input, s);
                Status::Again
            }
        };
        Output { live: status == Status::Again, state: Value::Null, ops, requests: vec![], status }
    }
}

/// The manifest of a codec that takes up to `inputs` inputs.
pub fn manifest(id: &'static str, version: &'static str, inputs: u64) -> Manifest<'static> {
    Manifest {
        id,
        version,
        kind: Kind::Native,
        abi_version: 1,
        architecture: None,
        roles: vec![Role::Codec],
        identification: Identification {
            extensions: vec![],
            magic: vec![],
            rank: Rank::Extension,
            supersedes: vec![],
            load_policy: LoadPolicy::Full,
            claims: vec![],
            container: None,
            ..Default::default()
        },
        profiles: vec![],
        unipath_drivers: vec![],
        value_layout_cddl: None,
        runtime_requirements: vec![],
        inputs,
        takes: vec![],
    }
}

/// The whole plugin around a decoder that has [`Make`].
#[macro_export]
macro_rules! codec_plugin {
    ($symbol:ident, $id:literal, $decoder:ty) => {
        $crate::codec_plugin!($symbol, $id, $decoder, 1);
    };
    ($symbol:ident, $id:literal, $decoder:ty, $inputs:expr) => {
        #[derive(Default)]
        pub struct CodecPlugin($crate::codec::Codec<$decoder>);

        impl $crate::Plugin for CodecPlugin {
            fn manifest() -> $crate::msg::Manifest<'static> {
                $crate::codec::manifest($id, <$decoder as $crate::codec::Make>::VERSION, $inputs)
            }
            fn new() -> Self {
                Self::default()
            }
            fn fixed(&mut self, value: &$crate::cbor::Value<'_>) -> Result<(), $crate::msg::StepError<'static>> {
                self.0.fixed(value)
            }
            fn step<'a>(&'a mut self, input: &'a $crate::msg::Input<'a>) -> $crate::msg::Output<'a> {
                self.0.step(input)
            }
        }

        $crate::export_plugin!($symbol, CodecPlugin);
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each byte once more.
    #[derive(Clone)]
    struct Copy;

    impl Decoder for Copy {
        fn decode(&mut self, data: &[u8], last: bool, out: &mut Out) -> pparse_codec::Progress {
            out.set_window(1 << 10);
            out.extend(data);
            Ok((data.len(), if last { Next::Done } else { Next::More(1) }))
        }
        fn save(&self, _: &mut Vec<u8>) {}
        fn load(&mut self, _: &mut Reader) -> Option<()> {
            Some(())
        }
    }

    impl Make for Copy {
        fn make(_: &[(Value, Value)]) -> Result<Self, &'static str> {
            Ok(Copy)
        }
    }

    /// A state is saved with its window, but for a host that says it needs no answer. Either way it is gone then.
    #[test]
    fn a_state_that_nobody_reads_is_only_dropped() {
        let span = Range { source: 1, offset: 0, length: 1 << 20 };
        let input = |live, save, bytes, windows| Input {
            node: NodeRef { id: 1, generation: 0 },
            span,
            fixed: Fixed::Digest(&[0; 32]),
            state: Value::Null,
            live,
            save,
            windows,
            replies: vec![],
            ends: vec![],
            budget: Budget { substeps: 1, ops: 1, bytes },
            inputs: vec![],
        };
        for (bytes, size) in [(1 << 24, Some(1 << 10)), (0, None)] {
            let mut c = Codec::<Copy>::default();
            c.fixed(&Value::Null).unwrap();
            assert!(c.step(&input(false, false, 1 << 24, vec![])).live);
            let window = Window { request: 1, range: Range { length: 5000, ..span }, data: &[7; 5000] };
            assert!(c.step(&input(true, false, 1 << 24, vec![window])).live);
            let out = c.step(&input(true, true, bytes, vec![]));
            assert_eq!((out.live, &out.status), (false, &Status::Again));
            match (&out.state, size) {
                (Value::Null, None) => {}
                (Value::Bytes(b), Some(n)) => assert!(b.len() > n),
                other => panic!("{other:?}"),
            }
            assert!(matches!(c.step(&input(true, false, 1 << 24, vec![])).status, Status::Failed(_)));
        }
    }
}
