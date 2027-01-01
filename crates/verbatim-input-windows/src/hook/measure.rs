//! What a key costs on the hook's thread, from the procedure's start to its
//! return, against Windows' limit on a low-level hook: run with
//! `cargo test -p verbatim-input-windows --release --lib -- --ignored --nocapture measure_a_key`.
//!
//! The key is the one that posts the most: a held caret key's press, which
//! posts its cut to speech and then itself to Core, each port waited on by a
//! thread of its own, Core's writing the keys' records as it takes each key. It is measured with the process otherwise idle, and
//! with another thread allocating and freeing without a pause, since each
//! post allocates from the process's heap.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use verbatim_input::{FromHook, KeySpeechEffect};
use verbatim_pipes::port_queue::{PortQueue, Received, port_queue};
use verbatim_recording::recorder::Stamped;
use verbatim_win32::scheduling::prioritize_role;

use super::tests::holding_state;
use super::*;
use crate::RecordsHalfFull;

/// Presses measured in each case of a run.
const PRESSES: u64 = 5_000;

/// How often a thread looks whether the measurement has ended.
const LOOK: Duration = Duration::from_millis(100);

/// How many keys, and cuts, the two ports' threads have taken.
#[derive(Default)]
struct Taken {
    keys: AtomicU64,
    cuts: AtomicU64,
}

/// Waits, without sleeping, till `count` reaches `keys`, for ten seconds at
/// most.
fn reaches(count: &AtomicU64, keys: u64) {
    let until = Instant::now() + Duration::from_secs(10);
    while count.load(Ordering::Acquire) < keys {
        assert!(Instant::now() < until, "a port's thread took no post");
        std::thread::yield_now();
    }
}

/// One transition of the right arrow, as Windows gives it.
fn right_arrow(message: u32) -> KBDLLHOOKSTRUCT {
    KBDLLHOOKSTRUCT {
        vkCode: 0x27,
        scanCode: 0x4D,
        flags: windows::Win32::UI::WindowsAndMessaging::KBDLLHOOKSTRUCT_FLAGS(
            if message == WM_KEYUP { 0x81 } else { 0x01 },
        ),
        ..KBDLLHOOKSTRUCT::default()
    }
}

/// The time of each of [`PRESSES`] presses, sorted.
fn presses(taken: &Taken) -> Vec<Duration> {
    let (keys, cuts) = (&taken.keys, &taken.cuts);
    let (first_key, first_cut) = (keys.load(Ordering::Acquire), cuts.load(Ordering::Acquire));
    let mut took: Vec<Duration> = (1..=PRESSES)
        .map(|press| {
            let down = right_arrow(WM_KEYDOWN);
            let started = Instant::now();
            let decided = transition(WPARAM(WM_KEYDOWN as usize), &down);
            let took = started.elapsed();
            assert_eq!(decided, KeyDecision::Swallow);
            transition(WPARAM(WM_KEYUP as usize), &right_arrow(WM_KEYUP));
            // Both threads wait again before the next key, as at a hand's
            // pace.
            reaches(keys, first_key + press);
            reaches(cuts, first_cut + press);
            took
        })
        .collect();
    took.sort_unstable();
    took
}

/// What speech's port takes, whose second part makes it as large as speech's own
/// item, of 88 bytes, stamped.
#[expect(dead_code, reason = "an item's size is what it costs to post")]
struct ForSpeech(Stamped<(KeySpeechEffect, KeySeq)>, [u64; 9]);

impl From<Stamped<(KeySpeechEffect, KeySeq)>> for ForSpeech {
    fn from(told: Stamped<(KeySpeechEffect, KeySeq)>) -> Self {
        Self(told, [0; 9])
    }
}

/// What Core's port takes of the hook's.
#[expect(dead_code, reason = "an item's size is what it costs to post")]
enum Took {
    Hooked(Stamped<FromHook>),
    HalfFull,
}

impl From<Stamped<FromHook>> for Took {
    fn from(told: Stamped<FromHook>) -> Self {
        Self::Hooked(told)
    }
}

impl From<RecordsHalfFull> for Took {
    fn from(RecordsHalfFull: RecordsHalfFull) -> Self {
        Self::HalfFull
    }
}

/// A thread that counts in `count` what it takes off `queue`, `before` it,
/// till `ended`.
fn taker<T: Send + 'static>(
    mut queue: PortQueue<T>,
    taken: &Arc<Taken>,
    ended: &Arc<AtomicBool>,
    count: fn(&Taken) -> &AtomicU64,
    mut before: impl FnMut() + Send + 'static,
) -> JoinHandle<()> {
    let (taken, ended) = (Arc::clone(taken), Arc::clone(ended));
    std::thread::spawn(move || {
        while !ended.load(Ordering::Acquire) {
            if let Received::Item(_) = queue.recv_timeout(LOOK) {
                before();
                count(&taken).fetch_add(1, Ordering::AcqRel);
            }
        }
    })
}

/// A thread that allocates and frees blocks of about an item's size without a
/// pause while `on`, till `ended`.
fn allocator(on: Arc<AtomicBool>, ended: Arc<AtomicBool>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        let mut held = VecDeque::new();
        while !ended.load(Ordering::Acquire) {
            if !on.load(Ordering::Acquire) {
                std::thread::park_timeout(Duration::from_millis(1));
                continue;
            }
            held.push_back(vec![1_u8; 64 + held.len() % 256]);
            if held.len() > 512 {
                held.pop_front();
            }
        }
    })
}

#[test]
#[ignore = "a measurement, not a check"]
fn measure_a_key_on_the_hook_thread() {
    let taken = Arc::new(Taken::default());
    let ended = Arc::new(AtomicBool::new(false));
    let allocating = Arc::new(AtomicBool::new(false));
    let (speech, cuts) = port_queue::<ForSpeech>().expect("a port");
    let (core, keys) = port_queue::<Took>().expect("a port");
    let memory = Box::leak(Box::new(
        verbatim_recording::memory::Memory::start(verbatim_recording::ids::LogId::Core {
            pid: std::num::NonZeroU32::MIN,
            generation: std::num::NonZeroU32::MIN,
        })
        .unwrap(),
    ));
    let (ring, mut records) = crate::records::ends(memory.recorder).unwrap();
    let speaking = taker(cuts, &taken, &ended, |taken| &taken.cuts, || {});
    let taking = taker(
        keys,
        &taken,
        &ended,
        |taken| &taken.keys,
        move || records.drain(),
    );
    let allocator = allocator(Arc::clone(&allocating), Arc::clone(&ended));

    prioritize_role("keyboard hook", crate::HOOK_PRIORITY);
    let (mut state, _publisher) = holding_state(&Arc::new(Mutex::new(Vec::new())));
    state.ports = KeyPorts::to_core(core, speech);
    state.records = Some(ring);
    HOOK_STATE.with(|held| *held.borrow_mut() = Some(state));
    presses(&taken);
    for (case, on) in [("idle", false), ("another thread allocating", true)] {
        allocating.store(on, Ordering::Release);
        let took = presses(&taken);
        let at = |thousandths: usize| took[(took.len() - 1) * thousandths / 1000];
        println!(
            "{case}: median {:?}, 99% {:?}, 99.9% {:?}, longest {:?}",
            at(500),
            at(990),
            at(999),
            at(1000)
        );
    }
    ended.store(true, Ordering::Release);
    HOOK_STATE.with(|held| drop(held.borrow_mut().take()));
    for thread in [allocator, speaking, taking] {
        thread.join().expect("the thread ends");
    }
}
