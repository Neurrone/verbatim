//! Compiles the suite's Windows Forms window, `fixtures/text_box_form.cs`,
//! next to the executables, where the suite's staging copies it from.

// A build script reports a failure by panicking, which fails the build
// (`docs/design/lints-and-unsafe.md`, section 1).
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
use std::process::Command;

#[path = "../../build-support/artifact_dir.rs"]
mod artifact_dir;

/// The references of a Windows Forms program.
const FORMS: &[&str] = &["System.Windows.Forms.dll", "System.Drawing.dll"];

/// Compiles `fixtures/text_box_form.cs` into `text_box_form.exe` beside the
/// executables, with the C# compiler of the .NET Framework 4.8.1 every
/// Windows 11 has, for the target's own architecture, so the window starts
/// in a few tenths of a second rather than after Windows PowerShell's
/// start, which on GitHub's runners took more than the tests' waits.
fn main() {
    let source = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("set by cargo"))
        .join("fixtures")
        .join("text_box_form.cs");
    println!("cargo:rerun-if-changed=fixtures/text_box_form.cs");
    if env::var("CARGO_CFG_TARGET_OS").expect("set by cargo") != "windows" {
        return;
    }
    let framework = match env::var("CARGO_CFG_TARGET_ARCH")
        .expect("set by cargo")
        .as_str()
    {
        "x86_64" => "Framework64",
        "aarch64" => "FrameworkArm64",
        other => panic!("no .NET Framework directory is known for {other}"),
    };
    let framework = PathBuf::from(env::var("SystemRoot").expect("Windows sets SystemRoot"))
        .join("Microsoft.NET")
        .join(framework)
        .join("v4.0.30319");
    let csc = framework.join("csc.exe");
    let mut command = Command::new(&csc);
    command.args(["/nologo", "/target:winexe", "/optimize+"]);
    for reference in FORMS {
        let path = framework.join(reference);
        assert!(path.is_file(), "{} is missing", path.display());
        command.arg(format!("/reference:{}", path.display()));
    }
    let out = artifact_dir::artifact_dir().join("text_box_form.exe");
    let output = command
        .arg(format!("/out:{}", out.display()))
        .arg(&source)
        .output()
        .unwrap_or_else(|error| panic!("{} could not start: {error}", csc.display()));
    assert!(
        output.status.success(),
        "{} failed with {}: {}{}",
        csc.display(),
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
