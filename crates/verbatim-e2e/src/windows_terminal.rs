//! The copy of Windows Terminal the terminal scenarios drive: the official
//! portable release, at a pinned version, kept apart from any Windows
//! Terminal the machine's user runs.
//!
//! Windows Terminal runs every window of one installation in one process.
//! A scenario that opened its window through `wt.exe` joined the user's own
//! terminal process, so anything that went wrong in that process ended the
//! user's terminals with it. The scenarios instead run the release's zip,
//! unpacked into a folder of its own under the stage, in portable mode (a
//! `.portable` file next to the executable): its settings live in that
//! folder, and since an unpackaged Windows Terminal names its
//! single-instance window class and mutex with a hash of its own
//! executable's path, it never hands its command line to the installed
//! one, nor the installed one to it. [`crate::portable`] downloads it.

use crate::portable::Release;

/// The pinned release: the version the development machine's own Windows
/// Terminal runs, so a scenario tests what its user has. The process that
/// owns a terminal's window is its [`Release::executable`]; it keeps its
/// settings and state in [`SETTINGS_FOLDER`].
pub const RELEASE: Release = Release {
    name: "Windows Terminal",
    version: "1.24.12741.0",
    folder: "windows-terminal-1.24.12741.0",
    executable: "WindowsTerminal.exe",
    // An empty file of this name puts it in portable mode.
    marker: ".portable",
    // As GitHub's release lists them, for the architecture this was built for,
    // which is the machine's own: builds never name a target.
    url: if cfg!(target_arch = "aarch64") {
        "https://github.com/microsoft/terminal/releases/download/v1.24.12741.0/Microsoft.WindowsTerminal_1.24.12741.0_arm64.zip"
    } else {
        "https://github.com/microsoft/terminal/releases/download/v1.24.12741.0/Microsoft.WindowsTerminal_1.24.12741.0_x64.zip"
    },
    sha256: if cfg!(target_arch = "aarch64") {
        "50af3d2c5ca3c278a601b4f7f12c533c1443a66e84359c3200cef2642d689100"
    } else {
        "7aaa8321064c45d5af79205db13deb87f146f644bd8abdfae29f0155d7ce744e"
    },
};

/// The folder, inside the release's, where portable mode keeps its settings
/// and state.
pub const SETTINGS_FOLDER: &str = "settings";
