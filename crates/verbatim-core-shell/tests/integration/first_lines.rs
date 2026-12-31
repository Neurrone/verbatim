//! What Core reads at its start, from a real folder.

use verbatim_core_shell::first;
use verbatim_recording::start::FileRead;
use verbatim_recording::utf16::Utf16;
use verbatim_test_temp::TempFolder;

/// Core's start holds the settings file's bytes, its arguments and each
/// variable Core reads, and the settings file is loaded from it.
#[test]
#[expect(clippy::disallowed_methods, reason = "the test makes its own files")]
fn cores_start_holds_its_settings_file_its_arguments_and_its_variables() {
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
    let loaded = first::loaded(&read, folder.path());
    assert!(
        matches!(loaded, verbatim_config::Loaded::File(_)),
        "{loaded:?}"
    );
}
