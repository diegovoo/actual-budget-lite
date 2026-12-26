//! Build script: generate Rust protobuf types from `proto/sync.proto`
//! with `prost-build` (field numbers verified against upstream master
//! and Actuali, see `proto/sync.proto`).
//!
//! `prost-build` needs a `protoc` binary: install it
//! (`sudo apt install protobuf-compiler`, or your distro's
//! equivalent) or set `PROTOC` to its path. If no protoc can be
//! found, the build fails with a clear error instead of silently
//! generating wrong types.

fn main() {
    let mut cfg = prost_build::Config::new();
    // Zero-copy `bytes::Bytes` for opaque envelope payloads (halves RAM peak on decode).
    cfg.bytes([".MessageEnvelope.content"]);
    cfg.compile_protos(&["proto/sync.proto"], &["proto/"])
        .expect("prost-build failed: is protoc installed? Set PROTOC to its path.");
    println!("cargo:rerun-if-changed=proto/sync.proto");
}
