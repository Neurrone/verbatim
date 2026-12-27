//! Builds the GUI's C++ layer: static wxWidgets (`build/wx.rs`), then the
//! cxx bridge (`src/bridge.rs`) and `cpp/gui.cpp` compiled against it, and
//! the link lines for both.

// A build script reports a failure by panicking, which fails the build.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

use std::env;
use std::path::PathBuf;

#[path = "../../build-support/artifact_dir.rs"]
mod artifact_dir;
#[path = "../../build-support/native_dir.rs"]
mod native_dir;
#[path = "build/wx.rs"]
mod wx;

/// The Windows libraries wxWidgets' base and core libraries call into.
const SYSTEM_LIBRARIES: &[&str] = &[
    "kernel32", "user32", "gdi32", "gdiplus", "msimg32", "comdlg32", "winspool", "winmm",
    "shell32", "shlwapi", "comctl32", "ole32", "oleaut32", "uuid", "rpcrt4", "advapi32", "version",
    "ws2_32", "wininet", "oleacc", "uxtheme", "imm32",
];

fn main() {
    for watched in ["build/wx.rs", "src/bridge.rs", "cpp/gui.h", "cpp/gui.cpp"] {
        println!("cargo:rerun-if-changed={watched}");
    }
    let wx = wx::prepare();

    cxx_build::bridge("src/bridge.rs")
        .file("cpp/gui.cpp")
        .std("c++17")
        // `wx/setup.h` for this build comes first, ahead of the generic one
        // among the public headers.
        .include(&wx.setup)
        .include(&wx.include)
        .define("__WXMSW__", None)
        .define("UNICODE", None)
        .define("_UNICODE", None)
        // The libraries are release builds; this keeps the headers' view of
        // the build the same.
        .define("NDEBUG", None)
        .flag("/utf-8")
        // Standard C++ exceptions, as the libraries were built with. Without
        // it `_CPPUNWIND` is undefined, the headers turn wxUSE_EXCEPTIONS
        // off, and wxApp's exception virtuals vanish from this side's view
        // of its vtable: the library's first virtual call through the
        // application object (CreateTraits, in wxEntryStart) then lands on
        // the wrong function and crashes.
        .flag("/EHsc")
        .compile("verbatim-gui-cpp");

    println!("cargo:rustc-link-search=native={}", wx.lib.display());
    for library in &wx.libraries {
        println!("cargo:rustc-link-lib=static={library}");
    }
    for library in SYSTEM_LIBRARIES {
        println!("cargo:rustc-link-lib=dylib={library}");
    }

    // The example's program needs Core's manifest, without which wxWidgets opens
    // a warning before any window (`verbatim-core-shell/build.rs`).
    let manifest = "../verbatim-core-shell/verbatim-core-rewrite.exe.manifest";
    println!("cargo:rerun-if-changed={manifest}");
    if env::var("CARGO_CFG_TARGET_ENV").ok().as_deref() == Some("msvc") {
        let folder = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
        println!("cargo:rustc-link-arg-examples=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-examples=/MANIFESTINPUT:{}",
            folder.join(manifest).display()
        );
    }
}
