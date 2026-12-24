//! Builds llhttp 9.3.0 (the release Node 22 ships) from `vendor/llhttp`.

use std::path::PathBuf;

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let vendor = root.join("../../vendor/llhttp");
    let sources = ["src/llhttp.c", "src/api.c", "src/http.c"];
    for path in sources.iter().copied().chain(["include/llhttp.h"]) {
        println!("cargo:rerun-if-changed={}", vendor.join(path).display());
    }
    let mut build = cc::Build::new();
    build.include(vendor.join("include")).warnings(false).extra_warnings(false);
    for source in sources {
        build.file(vendor.join(source));
    }
    build.compile("llhttp");
}
