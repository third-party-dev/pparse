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
    let mut fixed_enc = Vec::new();
    encode_value(&mut fixed_enc, fixed);
    let digest = sha256(&fixed_enc);
    let mut state = Vec::new();
    encode_value(&mut state, &Value::List(alloc::vec![Value::Text("probe"), Value::Text(name)]));
    let mut windows: Vec<(u64, Extent, Vec<u8>)> = Vec::new();
    let mut asked = 0u64;
    for step in 0..PROBE_STEPS {
        let input = msg::Input {
            node: msg::NodeRef { id: 1, generation: 0 },
            span,
            fixed: if step == 0 { msg::Fixed::Full { digest: &digest, value: fixed.clone() } } else { msg::Fixed::Digest(&digest) },
            state: decode_value(&state, &Limits::DEFAULT).ok()?,
            live: false,
            save: false,
            windows: windows.iter().map(|(id, range, data)| msg::Window { request: *id, range: *range, data }).collect(),
            replies: Vec::new(),
            ends: alloc::vec![msg::SourceEnd { source: span.source, end: msg::EndState::Final(span.offset + span.length) }],
            budget: msg::Budget { substeps: u64::MAX, ops: 1 << 20, bytes: 1 << 24 },
            inputs: Vec::new(),
        };
        let mut data = Vec::new();
        input.encode(&mut data);
        let reply = ctx.step(&data).ok()?;
        let out = msg::Output::decode(&reply, &Limits::DEFAULT).ok()?;
        if out.live || !out.ops.is_empty() {
            return None;
        }
        match out.status {
            msg::Status::Done(_) => return if let Value::Bool(b) = out.state { Some(b) } else { None },
            msg::Status::Wait => {}
            _ => return None,
        }
        let mut next = Vec::new();
        for r in &out.requests {
            let msg::Request::Bytes { id, ranges } = r else { return None };
            for r in ranges {
                let inside = r.source == span.source && r.offset >= span.offset && r.offset.checked_add(r.length)? <= span.offset + span.length;
                asked = asked.checked_add(r.length)?;
                if !inside || asked > PROBE_BYTES {
                    return None;
                }
                next.push((*id, *r, read(*r)));
            }
        }
        windows = next;
        state.clear();
        encode_value(&mut state, &out.state);
    }
    None
}
