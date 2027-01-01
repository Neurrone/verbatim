//! `verbatim-listener.exe`: the rewrite's focus listener, its root
//! (`verbatim_listener_logic::Listener`) served by the reader shell
//! over Core's pipes.
//!
//! Started with `--pipe-in <handle> --pipe-out <handle>
//! [--ignore-pids <pid,pid>]`
//! (`verbatim_process::links::arguments::rewrite::ListenerLine`), both handles
//! overlapped pipe ends it inherited. It reaches Windows through
//! `verbatim-reader-shell` alone.

use verbatim_listener_logic::root::ListenerRoot;
use verbatim_reader_shell::{Element, shell};
use verbatim_reading::platform::Runs;

fn main() {
    let (ignored, started) = verbatim_reader_shell::listener(env!("VERBATIM_COMMIT"));
    // The processes Core ignores, from the command line, which the
    // listener's `Start` holds. Its rules, Core's first message, start it.
    let make = move |_recorder| ListenerRoot::<Element>::new(ignored);
    shell::run(make, started, Runs::Listener)
}
