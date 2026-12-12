//! Embeds mockapp's manifest, which declares Common Controls v6 for its
//! real tree view (`src/tree_view.rs`), through the MSVC linker.

// A build script reports a failure by panicking, which fails the build
// (`docs/design/lints-and-unsafe.md`, section 1).
#![allow(clippy::panic)]

fn main() {
    println!("cargo:rerun-if-changed=mockapp.exe.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").ok().as_deref() != Some("msvc") {
        return;
    }
    let Some(dir) = std::env::var_os("CARGO_MANIFEST_DIR") else {
        panic!("cargo sets CARGO_MANIFEST_DIR for a build script");
    };
    let manifest = std::path::Path::new(&dir).join("mockapp.exe.manifest");
    // Resource 2, not 1: the process keeps the classic common controls,
    // which its edit control was written against, and the tree view alone
    // is created in an activation context made from this manifest.
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED,ID=2");
    println!(
        "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
        manifest.display()
    );
}
