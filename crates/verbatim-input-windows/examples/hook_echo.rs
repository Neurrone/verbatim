//! Manual sanity check for the keyboard hook: installs the real
//! `WH_KEYBOARD_LL` hook with a couple of bound gestures and prints each
//! gesture as it fires, then exits after a few seconds.
//!
//! This is a developer aid, not a test: it needs an interactive desktop and is
//! never run in CI. Run it with a timeout and press, for example, caps lock
//! plus V (bound below) to see the emitted gesture.
//!
//! ```text
//! cargo run -p verbatim-input-windows --example hook_echo
//! ```

// An example is a developer's tool, never shipped, held to the test
// code's rules (`docs/design/lints-and-unsafe.md`, section 1).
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

#[cfg(windows)]
fn main() {
    use std::time::{Duration, Instant};

    use verbatim_input::GestureMap;
    use verbatim_input::state::DecisionConfig;
    use verbatim_input_windows::InputHook;
    use verbatim_model::GestureId;

    let bindings = ["kb:v+verbatim", "kb:t+verbatim"]
        .into_iter()
        .map(|id| GestureId::parse(id).expect("valid gesture identifier"));
    let map = GestureMap::new(bindings);

    // The reports are printed on this thread, not the hook's, which must
    // never block.
    let (tx, rx) = crossbeam_channel::unbounded();
    let _hook = InputHook::start(
        DecisionConfig::default(),
        map,
        Box::new(|_, _| {}),
        Box::new(move |report| {
            let _ = tx.send(report);
        }),
        std::sync::Arc::new(verbatim_input_windows::ForegroundView::new()),
    )
    .expect("install hook");

    println!("Keyboard hook installed. Try caps lock + V or caps lock + T. Exiting in 8 seconds.");
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(verbatim_input_windows::KeyReport::Gesture {
                gesture, key_seq, ..
            }) => {
                println!(
                    "gesture: {} (trace {}, key {key_seq})",
                    gesture.gesture, gesture.trace_id
                );
            }
            Ok(other) => println!("{other:?}"),
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
        }
    }
    println!("Done; unhooking.");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("hook_echo only runs on Windows");
}
