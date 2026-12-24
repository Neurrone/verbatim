//! `mockapp` — the scripted UIA and MSAA provider test host (the scripted
//! provider of the real-API matrix and of recordings).
//!
//! Loads a JSON fixture tree, creates one real top-level Win32 window, and
//! answers `WM_GETOBJECT` as either a genuine out-of-process UIA provider
//! (`IRawElementProviderSimple`, `IRawElementProviderFragment`, and
//! `IRawElementProviderFragmentRoot`) or a genuine `IAccessible` (MSAA)
//! provider over the scripted tree, so Verbatim's real client stacks —
//! `verbatim-uia` and `verbatim-ia2` — and its arbitration logic can be
//! exercised cross-process with no real applications, on plain CI Windows
//! runners. See `fixture.rs` for the fixture format.
//!
//! Tier: tool. A real, separate-process Win32 application: its window runs on a single-threaded apartment whose message loop must keep pumping, since every provider object is apartment-bound; a stdin thread reads commands. `mockapp --fixture <path.json> --backend <uia|msaa> [--title <title>] [--show] [--count-registrations] [--no-ghosting]` prints `ready` once the provider answers, then applies each stdin command until `quit`, acknowledging it with `applied` or `rejected: <reason>` once it has taken effect. The fixture's fields are documented on `RawNode` in `fixture.rs`, and each command in `stdin.rs`. Used by `verbatim-api-matrix` and by `verbatim-uia`'s failure-path tests, which arm fault points and so need the `faults` feature.

// The scripted provider sleeps to stand in for a slow application.
// A test-only crate, which may panic as test code does.
#![allow(
    unsafe_code,
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::disallowed_methods,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::map_err_ignore,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]

mod common_controls;
mod edit;
mod fixture;
mod group_box;
mod hits;
mod list_view;
mod msaa;
mod stdin;
mod tree;
mod tree_view;
mod uia;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use verbatim_model::Backend;

/// Scripted UIA and MSAA provider host for cross-process client-stack tests.
#[derive(Parser)]
#[command(
    name = "mockapp",
    about = "Scripted UIA and MSAA provider host for cross-process client-stack tests"
)]
struct Cli {
    /// Path to a fixture JSON file describing the scripted tree.
    #[arg(long)]
    fixture: PathBuf,
    /// Which provider backend to answer `WM_GETOBJECT` as.
    #[arg(long)]
    backend: BackendArg,
    /// The host window's title.
    #[arg(long, default_value = "mockapp")]
    title: String,
    /// Shows the window, without making it the active one; hidden without
    /// this.
    #[arg(long)]
    show: bool,
    /// Counts client registrations for events on the UIA root, as UIA
    /// reports them (`IRawElementProviderAdviseEvents`), for the tests that
    /// check a client removed its handlers; it changes the calls UIA makes,
    /// so it is off otherwise.
    #[arg(long)]
    count_registrations: bool,
    /// Has Windows put no ghost in place of the window once it is hung
    /// (`DisableProcessWindowsGhosting`), as some applications do.
    #[arg(long)]
    no_ghosting: bool,
}

/// The `--backend` values `mockapp` accepts, translated to
/// [`verbatim_model::Backend`] once parsed.
#[derive(Clone, Copy, ValueEnum)]
enum BackendArg {
    /// Answer as a UIA provider.
    Uia,
    /// Answer as an MSAA (`IAccessible`) provider.
    Msaa,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mockapp: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: &Cli) -> Result<(), Box<dyn std::error::Error>> {
    if cli.no_ghosting {
        // SAFETY: takes nothing, and says only how Windows shows this
        // process's hung windows.
        unsafe { windows::Win32::UI::WindowsAndMessaging::DisableProcessWindowsGhosting() };
    }
    let mut root = fixture::load(&cli.fixture)?;
    let native = root.take_native();
    let edit = root.edit_kind();
    let tree = std::sync::Arc::new(std::sync::Mutex::new(tree::Tree::build(root)));
    if cli.count_registrations {
        uia::count_registrations();
    }
    let backend = match cli.backend {
        BackendArg::Uia => Backend::Uia,
        BackendArg::Msaa => Backend::Msaa,
    };
    window::run(backend, tree, native, &edit, &cli.title, cli.show)?;
    Ok(())
}
