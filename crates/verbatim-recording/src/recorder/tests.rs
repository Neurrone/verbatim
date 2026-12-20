//! The recorder's tests: where its counts run out, and a failure's text.

use std::num::NonZeroU32;

use super::log::{THREADS, cut_why, give, lose};
use super::*;

/// A sink that takes every line.
struct Taking;

impl Sink for Taking {
    fn append(&mut self, _line: Offered<'_>) -> Appended {
        Appended::Written(Placed::NotInRing)
    }

    fn append_last(&mut self, _lines: &[NumberedLine<'_>]) -> Appended {
        Appended::Written(Placed::NotInRing)
    }

    fn abandon(&mut self) {}
}

fn writing() -> Writing {
    Writing {
        sink: Box::new(Taking),
        next: NonZeroU64::MIN,
        lost: 0,
        threads: 0,
        stores: 1,
    }
}

fn log() -> Log {
    Log::new(
        (
            SERIALS.fetch_add(1, Ordering::Relaxed),
            LogId::Core {
                pid: NonZeroU32::MIN,
                generation: NonZeroU32::MIN,
            },
        ),
        Box::new(|| 0),
        Box::new(crate::memory::MemoryStore::default()),
        State::Stopped(StopWhy::Quit),
    )
}

#[test]
fn a_line_past_the_last_number_stops_recording() {
    let mut writing = writing();
    writing.next = NonZeroU64::MAX;
    assert!(matches!(
        give(&mut writing, "x\n", Role::Other),
        Err(StopWhy::Failed(_))
    ));
    assert!(matches!(lose(&mut writing), Err(StopWhy::Failed(_))));
}

#[test]
fn a_thread_past_the_last_number_stops_recording() {
    let mut writing = writing();
    writing.threads = u32::MAX;
    assert!(matches!(
        log().register(&mut writing),
        Err(StopWhy::Failed(_))
    ));
}

#[test]
fn an_object_past_the_last_id_is_refused() {
    let log = log();
    let mut writing = writing();
    let number = log.register(&mut writing).unwrap().unwrap();
    THREADS.with_borrow_mut(|threads| {
        let entry = threads
            .iter_mut()
            .find(|entry| entry.serial == log.serial)
            .unwrap();
        entry.objects = u32::MAX - 1;
    });
    assert!(matches!(log.next_object(), Minted::Id(id) if id.thread == number));
    assert!(matches!(log.next_object(), Minted::Full));
}

#[test]
fn a_failure_text_is_cut_at_a_character_edge() {
    let long = "é".repeat(WHY_LIMIT);
    let StopWhy::Failed(cut) = cut_why(&StopWhy::Failed(long)) else {
        panic!("a failure stays a failure");
    };
    assert_eq!(cut.len(), WHY_LIMIT);
    assert_eq!(
        cut_why(&StopWhy::Failed("short".to_owned())),
        StopWhy::Failed("short".to_owned())
    );
}
