//! The judge step: files between foreign bytes, cut at every byte, and damaged.

use pparse_plugin_mlir::Mlir;
use pparse_sdk::msg::hunt::End;
use pparse_sdk::trial::{buried, cuts, damaged};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../../../fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

#[test]
fn modules() {
    for name in ["mlir-empty-v0", "mlir-func-v1", "mlir-func-v4", "mlir-func-v6", "mlir-dense-v4", "mlir-dense-v6", "mlir-locs-v6", "mlir-resource-v3", "mlir-resource-v6", "mlir-unregistered-v6", "mlir-vhlo"] {
        let data = fixture(&format!("{name}.mlirbc"));
        for behind in [0, 1, 500] {
            let f = buried::<Mlir>(&data, "magic-0", 0, behind).unwrap();
            assert_eq!((f.start, f.length, f.end, f.evidence.as_str()), (0, data.len() as u64, End::Claimed, "sections"), "{name}");
        }
        // The version and the producer have to be there.
        assert!(cuts::<Mlir>(&data[..data.len().min(4000)], "magic-0", 0) < 40, "{name}");
    }
}

#[test]
fn any_bytes() {
    // `PPARSE_FUZZ_SECONDS` makes it go on for longer, with other data each time.
    let seconds = std::env::var("PPARSE_FUZZ_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(0);
    let began = std::time::Instant::now();
    let seed = if seconds > 0 { u64::from(std::process::id()) << 20 } else { 0x9e3779b97f4a7c15 };
    for (whole, place) in [(fixture("mlir-func-v6.mlirbc"), 0), (fixture("mlir-resource-v3.mlirbc"), 0)] {
        damaged::<Mlir>(&whole, &[place], seed, |round| round < 20_000 || began.elapsed().as_secs() < seconds);
    }
}
