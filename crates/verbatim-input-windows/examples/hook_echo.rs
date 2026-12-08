//! Manual sanity check for the keyboard hook: installs the real
//! `WH_KEYBOARD_LL` hook with the desktop layout's gestures and prints each
//! command it posts for the reducer, then exits after a few seconds.
//!
//! This is a developer aid, not a test: it needs an interactive desktop and is
//! never run in CI. Run it with a timeout and press, for example, caps lock
//! plus V (the menu's gesture) to see the command it posts.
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
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use verbatim_input::state::DecisionConfig;
    use verbatim_input::{KeyboardLayout, Tables};
    use verbatim_input_windows::{ForegroundView, InputHook, KeyCommand, KeyPorts, LastKey};
    use verbatim_model::GestureId;
    use verbatim_process::port_queue::{Received, port_queue};

    let tables = Tables::for_layout(
        KeyboardLayout::Desktop,
        GestureId::parse("kb:verbatim+v").expect("valid gesture identifier"),
    );
    // The commands are printed on this thread, not the hook's, which must
    // never block; the speech effects go to an inbox nothing reads.
    let (commands, mut taken) = port_queue::<KeyCommand>().expect("the commands' port");
    let (inbox, _speech) = verbatim_speech::channel_inbox();
    let _hook = InputHook::start(
        DecisionConfig::default(),
        tables.gesture_map(),
        KeyPorts::new(
            tables,
            commands,
            verbatim_speech::SpeechControl::with_inbox(inbox),
            Arc::new(LastKey::new()),
        ),
        Arc::new(ForegroundView::new()),
    )
    .expect("install hook");

    println!("Keyboard hook installed. Try caps lock + V. Exiting in 8 seconds.");
    let deadline = Instant::now() + Duration::from_secs(8);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match taken.recv_timeout(left) {
            Received::Item(command) => println!("{command:?}"),
            Received::TimedOut => {}
            Received::Closed => break,
        }
    }
    println!("Done; unhooking.");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("hook_echo only runs on Windows");
}
