//! Build script: generate Rust protobuf types from `proto/sync.proto`
//! with `prost-build` (field numbers verified against upstream master
//! and Actuali — see `proto/sync.proto`).
//!
//! `prost-build` needs a `protoc` binary. It honours the `PROTOC`
//! environment variable; if that is unset, this script falls back to
//! the protoc downloaded to `~/workspace/.tools/protoc/bin/protoc`
//! (protoc 25.3, build machine only — never shipped to the Pi).
//! Set `PROTOC` explicitly in `build.sh` / CI if you have protoc
//! elsewhere. If no protoc can be found, the build fails with a
//! clear error instead of silently generating wrong types.

use std::path::PathBuf;

fn main() {
    if std::env::var_os("PROTOC").is_none() {
        if let Some(home) = std::env::var_os("HOME") {
            let bundled = PathBuf::from(home)
                .join("workspace/.tools/protoc/bin/protoc");
            if bundled.is_file() {
                std::env::set_var("PROTOC", &bundled);
            }
        }
    }
    prost_build::Config::new()
        .compile_protos(&["proto/sync.proto"], &["proto/"])
        .expect("prost-build failed: is protoc installed? Set PROTOC to its path.");
    println!("cargo:rerun-if-changed=proto/sync.proto");
}
