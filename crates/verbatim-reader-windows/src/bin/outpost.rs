//! `verbatim-outpost-rewrite.exe`: the rewrite's outpost, its root
//! (`verbatim_outpost_logic_rewrite::Outpost`) served by the reader shell
//! over Core's pipes.
//!
//! Started with `--pipe-in <handle> --pipe-out <handle>`, and
//! `--classic-uia` when its workers read by plain calls rather than remote
//! programs (`verbatim_process::arguments::rewrite::OutpostLine`), both
//! handles overlapped pipe ends it inherited. It starts with no program and
//! hooks nothing (`docs/design/protocol.md`, changes 2 and 8). It reaches
//! Windows through `verbatim-live` alone.
//!
//! The crate `verbatim-reader-windows` holds the rewrite's two reader binaries, this and `listener.rs`. Each `main` starts its reader through `verbatim-live` (`reader::outpost` or `reader::listener`), makes its role's root and runs the reader shell over it, on the process's main thread. Tier: Windows-specific. It depends on no Windows crate and no Windows binding but `verbatim-live` (`xtask/src/tiers.rs`, `DOORS`), and is in no role, so it reaches both roles' logic crates while neither reaches it. Its tests launch the two binaries over pipes (`tests/shell.rs`).

use verbatim_live::System;
use verbatim_live::reader::{self, platform::Element, shell};
use verbatim_outpost_logic_rewrite::root::OutpostRoot;
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::Recorded;

fn main() {
    let (runs, started) = reader::outpost(env!("VERBATIM_COMMIT"));
    // The root and the callbacks make plain calls whatever the mode. The
    // root holds its program's run through the recorded process calls.
    let make = |recorder: &'static Recorder| {
        OutpostRoot::<Element, _>::new(Recorded::new(System, recorder))
    };
    shell::run(make, started, runs)
}
