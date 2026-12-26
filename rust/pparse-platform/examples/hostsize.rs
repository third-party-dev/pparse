//! A tiny embedder that links every plugin loader, to measure what the `wasm-wasmi` feature
//! costs in binary size: `cargo build --release --example hostsize [--features wasm-wasmi]`.
use pparse_core::Plugins;
use pparse_platform::{NativePlugins, RpcCommand, RpcPlugins};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(path) = args.first() else { return };
    let mut native = NativePlugins::new();
    let _ = native.add(std::path::Path::new(path), "x");
    let mut rpc = RpcPlugins::new();
    let _ = rpc.add("x", RpcCommand::new(path, &[]));
    #[cfg(feature = "wasm-wasmi")]
    {
        let mut wasm = pparse_platform::WasmPlugins::new();
        if let Ok(m) = pparse_platform::WasmModule::from_file(std::path::Path::new(path), "x") {
            wasm.add(m);
        }
        println!("{:?}", wasm.version("x"));
    }
    println!("{:?} {:?}", native.version("x"), rpc.version("x"));
}
