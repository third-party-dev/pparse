//! Schema bundles (cddl/manifest.cddl `schema-bundle`): round trip, and rejected shapes.

use pparse_cbor::Limits;
use pparse_msg::{BundleFile, BundleFormat, BundleProfile, Identification, LoadPolicy, Rank, SchemaBundle};

fn bundle() -> SchemaBundle<'static> {
    SchemaBundle {
        id: "tflite-schemas",
        version: "1",
        plugin: "flatbuffers",
        plugin_version: "0.1.0",
        profiles: vec![BundleProfile {
            name: "tflite",
            file: "tflite.bfbs",
            identification: Identification {
                extensions: vec![".tflite"],
                magic: vec![(4, b"TFL3")],
                rank: Rank::Magic,
                supersedes: vec![],
                load_policy: LoadPolicy::Lazy,
                claims: vec![],
                container: None,
                ..Default::default()
            },
        }],
        files: vec![BundleFile { path: "tflite.bfbs", format: BundleFormat::Bfbs, digest: &[7u8; 32] }],
    }
}

#[test]
fn round_trips_canonically() {
    let b = bundle();
    let mut bytes = Vec::new();
    b.encode(&mut bytes);
    let back = SchemaBundle::decode(&bytes, &Limits::DEFAULT).unwrap();
    assert_eq!(back, b);
    let mut again = Vec::new();
    back.encode(&mut again);
    assert_eq!(again, bytes);
}

#[test]
fn rejects_bad_digests_ids_and_empty_lists() {
    let mut b = bundle();
    b.files[0].digest = &[1u8; 5];
    let mut bytes = Vec::new();
    b.encode(&mut bytes);
    assert!(SchemaBundle::decode(&bytes, &Limits::DEFAULT).is_err());

    let mut b = bundle();
    b.plugin = "Not-An-Id";
    let mut bytes = Vec::new();
    b.encode(&mut bytes);
    assert!(SchemaBundle::decode(&bytes, &Limits::DEFAULT).is_err());

    let mut b = bundle();
    b.files.clear();
    let mut bytes = Vec::new();
    b.encode(&mut bytes);
    assert!(SchemaBundle::decode(&bytes, &Limits::DEFAULT).is_err());

    assert!(SchemaBundle::decode(&[0xa0], &Limits::DEFAULT).is_err());
}
