//! `verbatim-console-client <title>`: the client the test console runs in its
//! console host (`src/lib.rs`). It sets the console's title exactly as given
//! and waits until the console's job ends it.
//!
//! It is compiled alone by the build script, with no dependencies, so it
//! declares the few functions it calls itself. It is native because
//! Windows PowerShell did not set the title in time under load, and
//! `cmd.exe`'s `title` prefixes "Administrator: " when elevated.

// A test-only crate, which may panic as test code does.
#![allow(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used,
    unsafe_code
)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStrExt as _;
use std::process::ExitCode;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetConsoleTitleW(title: *const u16) -> i32;
    fn GetLastError() -> u32;
}

/// `text` as a nul-terminated wide string.
fn wide(text: &OsString) -> Vec<u16> {
    text.encode_wide().chain(Some(0)).collect()
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(title), None) = (args.next(), args.next()) else {
        eprintln!("usage: verbatim-console-client <title>");
        return ExitCode::FAILURE;
    };
    let title = wide(&title);
    // SAFETY: a nul-terminated title alive across the call.
    if unsafe { SetConsoleTitleW(title.as_ptr()) } == 0 {
        // SAFETY: no preconditions.
        let error = unsafe { GetLastError() };
        eprintln!("verbatim-console-client: the title was not set: error {error}");
        return ExitCode::FAILURE;
    }
    // The console's job ends this process with its console host.
    loop {
        std::thread::park();
    }
}
