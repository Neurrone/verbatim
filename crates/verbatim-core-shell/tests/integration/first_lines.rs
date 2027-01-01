//! What Core reads at its start, from a real folder.

use verbatim_core_shell::{first, harness};
use verbatim_recording::start::FileRead;
use verbatim_recording::utf16::Utf16;
use verbatim_test_temp::TempFolder;

/// The test below, as its program names it.
const NAME: &str =
    "first_lines::cores_start_holds_its_settings_file_its_arguments_and_its_variables";

/// Core's start holds the settings file's bytes, its arguments and each
/// variable Core reads with its value, and the settings file is loaded from it.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "the test makes its own files and process"
)]
fn cores_start_holds_its_settings_file_its_arguments_and_its_variables() {
    // A variable is given to a process of its own that runs this test.
    let pipe = "a-pipe-of-this-test";
    if std::env::var_os(harness::CONTROL_PIPE).is_none() {
        let this = std::env::current_exe().expect("this test's program");
        let ran = std::process::Command::new(this)
            .args(["--exact", NAME, "--nocapture"])
            .env(harness::CONTROL_PIPE, pipe)
            .output()
            .expect("the test runs");
        let told = String::from_utf8_lossy(&ran.stdout);
        assert!(
            ran.status.success() && told.contains("1 passed"),
            "{told}{}",
            String::from_utf8_lossy(&ran.stderr)
        );
        return;
    }
    let folder = TempFolder::new("core-first-lines");
    let bytes = b"[reader]\n".to_vec();
    std::fs::write(folder.path().join("settings.toml"), &bytes).expect("the settings file");
    let arguments = vec![std::ffi::OsString::from("--extensions-off")];
    let read = first::read_start(&arguments, folder.path());
    assert_eq!(read.settings, FileRead::Blob(bytes));
    assert_eq!(read.arguments, [Utf16::from("--extensions-off")]);
    let names: Vec<_> = read
        .variables
        .iter()
        .map(|variable| variable.name.as_str())
        .collect();
    assert_eq!(names, first::VARIABLES);
    let named = first::variable(&read, harness::CONTROL_PIPE);
    assert_eq!(named, Some(pipe.into()));
    let loaded = first::loaded(&read, folder.path());
    assert!(
        matches!(loaded, verbatim_settings::Loaded::File(_)),
        "{loaded:?}"
    );
}
