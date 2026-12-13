//! Protobuf types generated from `proto/sync.proto` by `prost-build`
//! (see `build.rs`). Field numbers are the verified upstream ones;
//! see the round-trip test in `tests/sync.rs`, which decodes a
//! `SyncRequest` encoded by the real `@actual-app/crdt` package
//! (Node) and re-encodes it byte-for-byte.

pub mod sync {
    // prost-build 0.14 names the generated file after the proto
    // package; `proto/sync.proto` deliberately declares no package
    // (it is a verbatim copy of upstream's file), so the output is
    // `_.rs`. If the proto ever gains a `package` line, rename this.
    include!(concat!(env!("OUT_DIR"), "/_.rs"));
}
