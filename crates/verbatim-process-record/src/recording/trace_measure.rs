//! What a line costs the thread that writes it, with the ring copied to a file meanwhile
//! and without (`books/dev/src/reference/performance/core.md`, "A line of a process's
//! log"), over a product-sized section. It needs no desktop. Run in a release build, alone:
//!
//! `cargo test --release -p verbatim-process-record --lib measure_a_line_while_it_is_copied -- --ignored --nocapture`

use std::num::{NonZeroU32, NonZeroU64};
use std::time::{Duration, Instant};
use verbatim_recording::recorder::route::Route;
use verbatim_recording::recorder::testing::TestLines as _;

use verbatim_recording::ids::LogId;
use verbatim_recording::line::{
    Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart, Windows,
};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::ring::{RingReader, SLOT_BYTES, ring};
use verbatim_recording::start::Start;
use verbatim_recording::utf16::Utf16;
use verbatim_test_temp::TempFolder;
use verbatim_win32::section::Section;

use super::copier::Copier;
use super::trace::RING_BYTES;

/// A hand-off's content of about the size of a reader's message.
#[derive(serde::Serialize)]
struct Message {
    name: &'static str,
    role: u32,
    states: [u64; 4],
    value: &'static str,
}

/// The percentile `p` of sorted `times`, in nanoseconds.
fn percentile(times: &[u64], p: usize) -> u64 {
    times[(times.len() - 1) * p / 100]
}

/// The message each measured hand-off holds.
const MESSAGE: Message = Message {
    name: "Untitled - Notepad",
    role: 50_032,
    states: [1_048_576, 0, 7, 3],
    value: "the quick brown fox jumps over the lazy dog",
};

/// A recorder over the ring in `section`.
fn recorder_over(section: &Section) -> Recorder {
    let (sink, store) = ring(section.map().unwrap(), SLOT_BYTES).unwrap();
    let clock = std::sync::atomic::AtomicU64::new(1);
    Recorder::start(
        Box::new(sink),
        Box::new(store),
        LogId::Core {
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
        },
        &Header {
            version: VERSION,
            commit: "measure".to_owned(),
            profile: Profile::Release,
            windows: Windows {
                build: 1,
                revision: 0,
                display_version: Utf16::from("measure"),
                uia_core: Utf16::from("measure"),
            },
            frequency: NonZeroU64::MIN,
            offset: 0,
            video: VideoStart::None,
        },
        ProcessStart {
            pid: NonZeroU32::MIN,
            image: Utf16::from("measure.exe"),
            created: 1,
            start: Start::Unreplayed,
        },
        ThreadStart {
            name: Some("measure".to_owned()),
            role: ThreadRole::Named("measure".to_owned()),
            apartment: Apartment::None,
        },
        Box::new(move || clock.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
    )
    .unwrap()
}

/// The median time of a line, short, of a [`Message`] and a take, in batches of 32
/// about as far apart as a flood's, without a copier and with the product's.
#[test]
#[ignore = "a measurement, run by hand in a release build"]
fn measure_a_line_while_it_is_copied() {
    const BOUND: Duration = Duration::from_secs(10);
    let folder = TempFolder::new("measure-copied");
    for copied in [false, true] {
        let section = Section::new(RING_BYTES).unwrap();
        let recorder = recorder_over(&section);
        let copier = copied.then(|| {
            let view = RingReader::of(section.map().unwrap()).unwrap();
            Copier::start(view, folder.path(), LogId::Guardian).unwrap()
        });
        // The ring is written before any time is taken, in steps its copier
        // keeps up with.
        for step in 0..900_000 {
            recorder.clock(step);
            if step % 90_000 == 0 {
                assert!(copier.as_ref().is_none_or(|copier| copier.finish(BOUND)));
            }
        }
        let mut times = [Vec::new(), Vec::new(), Vec::new()];
        for batch in 0..9_000 {
            let paced = Instant::now();
            while paced.elapsed() < Duration::from_micros(640) {}
            let taken = if batch % 3 == 2 { 32 } else { 0 };
            let sent: Vec<_> = (0..taken)
                .map(|step| recorder.send(Route::CoreInbox, step))
                .collect();
            let started = Instant::now();
            match batch % 3 {
                0 => (0..32).for_each(|step| recorder.clock(step)),
                1 => (0..32).for_each(|_| {
                    let _stamped = recorder.send(Route::CoreInbox, &MESSAGE);
                }),
                _ => sent.into_iter().for_each(|sent| {
                    let _taken = recorder.take(sent);
                }),
            }
            times[batch % 3].push(u64::try_from(started.elapsed().as_nanos()).unwrap() / 32);
        }
        for (what, times) in ["short", "message", "take"].into_iter().zip(&mut times) {
            times.sort_unstable();
            println!("copied {copied}, {what}: {} ns", percentile(times, 50));
        }
        assert!(copier.is_none_or(|copier| copier.ended().is_none()));
    }
}
