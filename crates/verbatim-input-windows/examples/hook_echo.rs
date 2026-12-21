//! Manual sanity check for the keyboard hook: installs the real
//! `WH_KEYBOARD_LL` hook with the desktop layout's gestures and prints each
//! key it puts in Core's ring, then exits after a few seconds.
//!
//! This is a developer aid, not a test: it needs an interactive desktop and is
//! never run in CI. Run it with a timeout and press, for example, caps lock
//! plus V (the menu's gesture) to see the key it hands Core.
//!
//! ```text
//! cargo run -p verbatim-input-windows --example hook_echo
//! ```

// An example is a developer's tool, never shipped, held to the test
// code's rules.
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
    use verbatim_input_windows::{ForegroundView, InputHook, KeyPorts, LastKey};
    use verbatim_model::GestureId;
    use verbatim_process::link::{RootPort, Woke};
    use verbatim_process::port_queue::port_queue;
    use verbatim_recording::recorder::{Carrier, unrecorded};

    let tables = Tables::for_layout(
        KeyboardLayout::Desktop,
        GestureId::parse("kb:verbatim+v").expect("valid gesture identifier"),
    );
    // The keys are printed on this thread, not the hook's, which must
    // never block; the speech effects go to a port nothing reads.
    let mut port = RootPort::<()>::new().expect("Core's port");
    let (ring, mut taker) = port.ring(1024).expect("Core's ring");
    let (speech, _speech_taken) =
        port_queue::<verbatim_speech::QueueItem>().expect("the speech queue's port");
    let _hook = InputHook::start(
        DecisionConfig::default(),
        tables.gesture_map(),
        (
            KeyPorts::to_core(
                ring,
                speech,
                Arc::new(LastKey::new()),
                Carrier::of(unrecorded()),
            ),
            // No view is published, so no key is held.
            ForegroundView::new().1,
            // No Core's thread stamps it, so it always reads waiting.
            verbatim_process::guardian::page::StampWriter::private().1,
        ),
        // A panic on the hook's thread ends this example once unhooked.
        || std::process::abort(),
    )
    .expect("install hook");

    println!("Keyboard hook installed. Try caps lock + V. Exiting in 8 seconds.");
    let deadline = Instant::now() + Duration::from_secs(8);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match port.wait(Some(left)).expect("the port's wait") {
            Woke::Io(completion) if taker.woke(&completion) => {
                for item in taker.take() {
                    println!("{:?}", item.item());
                }
            }
            Woke::Io(_) | Woke::Inbox(_) => {}
            Woke::Due => break,
        }
    }
    println!("Done; unhooking.");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("hook_echo only runs on Windows");
}
