//! Template for plugin step fuzzing: arbitrary bytes as the `Input` of a plugin's step, through
//! the SDK context exactly as a host would deliver them. To fuzz another plugin, change the
//! `Plugin` type below and the dependency in Cargo.toml.
//!
//! Invariants: no panic; a returned Output is a valid canonical message.
#![no_main]
use libfuzzer_sys::fuzz_target;
use pparse_cbor::Limits;
use pparse_msg::Output;
use pparse_plugin_conformance::Conformance as PluginUnderTest;
use pparse_sdk::Context;

fuzz_target!(|data: &[u8]| {
    let mut ctx = Context::<PluginUnderTest>::new();
    let off = ctx.alloc(data.len() as u32);
    ctx.input_mut(off, data.len() as u32).unwrap().copy_from_slice(data);
    let packed = ctx.step(off, data.len() as u32);
    if packed != 0 {
        let (o, l) = ((packed >> 32) as u32, (packed & 0xffff_ffff) as u32);
        let bytes = ctx.arena().slice(o, l).unwrap().to_vec();
        let out = Output::decode(&bytes, &Limits::default()).expect("plugin produced an invalid Output");
        let mut again = Vec::new();
        out.encode(&mut again);
        assert_eq!(again, bytes);
    }
});
