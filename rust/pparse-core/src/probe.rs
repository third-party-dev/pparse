//! Runs a plugin's probe step for the scanner (spec/identification.md, "The probe step").
//!
//! A probe is a short exchange with a context that is thrown away: no store, no driver, no ops. The
//! plugin may only ask for bytes, and only a bounded amount of them.

use crate::driver::{Context, Plugins, Sources};
use crate::scanner::{Entry, FixedChoice, Prober, Sample};
use crate::store::Extent;
use alloc::vec::Vec;
use pparse_cbor::{Limits, Value, decode_value, encode_value};
use pparse_digest::sha256;
use pparse_msg as msg;

/// How many steps a probe may take, and how many bytes it may ask for in all of them.
pub const PROBE_STEPS: usize = 8;
pub const PROBE_BYTES: u64 = 256 << 10;

/// Probes a source with the plugins themselves.
pub struct PluginProber<'a, P, S> {
    pub plugins: &'a mut P,
    pub sources: &'a mut S,
    /// The whole source.
    pub span: Extent,
    /// The bytes of the bundle file an entry opens with.
    pub bundle_file: &'a mut dyn FnMut(&Entry) -> Option<Vec<u8>>,
}

impl<P: Plugins, S: Sources> Prober for PluginProber<'_, P, S> {
    fn probe(&mut self, entry: &Entry, sample: &Sample) -> Option<bool> {
        let bundle;
        let fixed = match &entry.fixed {
            FixedChoice::None => Value::Null,
            FixedChoice::Value(b) => decode_value(b, &Limits::DEFAULT).ok()?,
            FixedChoice::BundleFile(_) => {
                bundle = (self.bundle_file)(entry)?;
                Value::Bytes(&bundle)
            }
        };
        let mut ctx = self.plugins.probe_context(&entry.plugin)?;
        run(&mut *ctx, &mut |r| self.sources.read_up_to(r), self.span, &fixed, sample.name)
    }
}

/// One probe of `span`, whose bytes `read` gives.
pub(crate) fn run(ctx: &mut dyn Context, read: &mut dyn FnMut(Extent) -> Vec<u8>, span: Extent, fixed: &Value, name: &str) -> Option<bool> {
    match exchange(ctx, read, span, fixed, &Value::List(alloc::vec![Value::Text("probe"), Value::Text(name)])) {
        Ended::Done(state) => match decode_value(&state, &Limits::DEFAULT) {
            Ok(Value::Bool(b)) => Some(b),
            _ => None,
        },
        _ => None,
    }
}

/// How an exchange with a context that is thrown away ended.
pub(crate) enum Ended {
    /// With this encoded state.
    Done(Vec<u8>),
    Trap,
    /// Too many steps or bytes.
    Limit,
    /// The plugin did something that it may not do here.
    Invalid,
}

/// The steps of a probe or a judge, which begin with `state`.
pub(crate) fn exchange(ctx: &mut dyn Context, read: &mut dyn FnMut(Extent) -> Vec<u8>, span: Extent, fixed: &Value, state: &Value) -> Ended {
    let mut fixed_enc = Vec::new();
    encode_value(&mut fixed_enc, fixed);
    let digest = sha256(&fixed_enc);
    let mut first = Vec::new();
    encode_value(&mut first, state);
    let mut state = first;
    let end = span.offset.saturating_add(span.length);
    let mut windows: Vec<(u64, Extent, Vec<u8>)> = Vec::new();
    let mut asked = 0u64;
    for step in 0..PROBE_STEPS {
        let Ok(now) = decode_value(&state, &Limits::DEFAULT) else { return Ended::Invalid };
        let input = msg::Input {
            node: msg::NodeRef { id: 1, generation: 0 },
            span,
            fixed: if step == 0 { msg::Fixed::Full { digest: &digest, value: fixed.clone() } } else { msg::Fixed::Digest(&digest) },
            state: now,
            live: false,
            save: false,
            windows: windows.iter().map(|(id, range, data)| msg::Window { request: *id, range: *range, data }).collect(),
            replies: Vec::new(),
            ends: alloc::vec![msg::SourceEnd { source: span.source, end: msg::EndState::Final(end) }],
            budget: msg::Budget { substeps: u64::MAX, ops: 1 << 20, bytes: 1 << 24 },
            inputs: Vec::new(),
        };
        let mut data = Vec::new();
        input.encode(&mut data);
        let Ok(reply) = ctx.step(&data) else { return Ended::Trap };
        let Ok(out) = msg::Output::decode(&reply, &Limits::DEFAULT) else { return Ended::Invalid };
        if out.live || !out.ops.is_empty() {
            return Ended::Invalid;
        }
        state.clear();
        encode_value(&mut state, &out.state);
        match out.status {
            msg::Status::Done(_) => return Ended::Done(state),
            msg::Status::Wait => {}
            _ => return Ended::Invalid,
        }
        let mut next = Vec::new();
        for r in &out.requests {
            let msg::Request::Bytes { id, ranges } = r else { return Ended::Invalid };
            for r in ranges {
                if r.source != span.source || r.offset < span.offset || r.offset.checked_add(r.length).is_none_or(|e| e > end) {
                    return Ended::Invalid;
                }
                asked = asked.saturating_add(r.length);
                if asked > PROBE_BYTES {
                    return Ended::Limit;
                }
                next.push((*id, *r, read(*r)));
            }
        }
        windows = next;
    }
    Ended::Limit
}
