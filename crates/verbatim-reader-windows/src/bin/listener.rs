//! `verbatim-listener-rewrite.exe`: the rewrite's focus listener, its root
//! (`verbatim_listener_logic_rewrite::Listener`) served by the reader shell
//! over Core's pipes (`books/dev/src/reference/crates/verbatim-reader-windows.md`).
//!
//! Started with `--pipe-in <handle> --pipe-out <handle>
//! [--ignore-pids <pid,pid>]`
//! (`verbatim_process::arguments::rewrite::ListenerLine`), both handles
//! overlapped pipe ends it inherited. It reaches Windows through
//! `verbatim-live` alone.

use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_live::reader::{self, platform::Element, shell};
use verbatim_reader_rules_rewrite::platform::Runs;

fn main() {
    let (ignored, started) = reader::listener(env!("VERBATIM_COMMIT"));
    // The processes Core ignores, from the command line, which the
    // listener's `Start` holds (`docs/design/recording.md`, "Inputs that do
    // not come through an API today").
    let make = move |_recorder| ListenerRoot::<Element>::new(ignored);
    shell::run_listener(make, started, Runs::Listener)
}
