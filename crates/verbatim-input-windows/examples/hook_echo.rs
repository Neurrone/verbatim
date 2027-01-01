//! Manual sanity check for the keyboard hook: installs the real
//! `WH_KEYBOARD_LL` hook with the desktop layout's gestures and prints each
//! key it posts to Core's port, then exits after a few seconds.
//!
//! This is a developer aid, not a test: it needs an interactive desktop and is
//! never run in CI. Run it with a timeout and press, for example, Insert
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
    use std::time::{Duration, Instant};

    use verbatim_input::FromHook;
    use verbatim_input::state::DecisionConfig;
    use verbatim_input::{HookRules, HookTable, KeySpeechEffect, KeyUse};
    use verbatim_input_windows::{
        ForegroundView, InputHook, KeyPorts, RecordsHalfFull, TableInForce,
    };
    use verbatim_model::{GestureId, KeySeq};
    use verbatim_pipes::port_queue::{Received, port_queue};
    use verbatim_recording::recorder::Stamped;
    use verbatim_recording::recorder::unrecorded;
    use verbatim_win32::busy_stamp::StampWriter;

    /// A key, where the hook told one.
    struct Took(Option<Stamped<FromHook>>);

    impl From<Stamped<FromHook>> for Took {
        fn from(told: Stamped<FromHook>) -> Self {
            Self(Some(told))
        }
    }

    impl From<RecordsHalfFull> for Took {
        fn from(RecordsHalfFull: RecordsHalfFull) -> Self {
            Self(None)
        }
    }

    let gestures = [
        ("kb:verbatim+v", KeyUse::Swallowed),
        ("kb:rightarrow", KeyUse::Held),
        ("kb:enter", KeyUse::HeldOnly),
        ("kb:escape", KeyUse::Observed),
    ]
    .map(|(raw, key_use)| (GestureId::parse(raw).expect("a gesture"), key_use));
    let first = HookTable::first(HookRules {
        config: DecisionConfig::of_test(),
        gestures: gestures.into_iter().collect(),
    });
    // The keys are printed on this thread, not the hook's, which must
    // never block; the speech effects go to a port nothing reads.
    let (core, mut taken) = port_queue::<Took>().expect("Core's port");
    let (speech, _speech_taken) =
        port_queue::<Stamped<(KeySpeechEffect, KeySeq)>>().expect("speech's port");
    let _hook = InputHook::start_recorded(
        (
            (
                KeyPorts::to_core(core, speech),
                TableInForce::new(first).1,
                // No view is published, so no key is held.
                ForegroundView::new().1,
                // No Core's thread stamps it, so it always reads waiting.
                StampWriter::private().1,
            ),
            // A panic on the hook's thread ends this example once unhooked.
            || std::process::abort(),
        ),
        unrecorded(),
    )
    .expect("install hook");

    println!("Keyboard hook installed. Try Insert + V. Exiting in 8 seconds.");
    let deadline = Instant::now() + Duration::from_secs(8);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match taken.recv_timeout(left) {
            Received::Item(Took(Some(told))) => println!("{:?}", told.item()),
            Received::Item(Took(None)) | Received::Io(_) => {}
            Received::TimedOut | Received::Closed => break,
        }
    }
    println!("Done; unhooking.");
}

#[cfg(not(windows))]
fn main() {
    eprintln!("hook_echo only runs on Windows");
}
