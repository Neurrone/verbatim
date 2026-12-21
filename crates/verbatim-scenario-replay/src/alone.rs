//! One reader's log replayed alone, for a test that runs a real reader
//! against a stand-in Core on real pipes: each turn of its threads in its
//! recorded order, as the whole replay runs them, Core's messages taken as
//! its `receive` lines hold them, and what it wrote held against what the
//! stand-in read, in order.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_recording::line::Kind;
use verbatim_recording::load::Log;

use crate::delivery::Delivery;
use crate::delivery::table::{At, Deliveries};
use crate::judge::Judge;
use crate::reader::{Reader, Written};
use crate::recording::{Process, ReaderThread, Role};
use crate::world::World;
use crate::{origin_of, turns};

/// What a reader's replay alone did, and what of it differs from its
/// recording.
#[derive(Debug)]
pub struct ReaderReplayed {
    /// The misses and departures.
    pub judge: Judge,
    /// Its messages to Core, in order.
    pub written: Vec<serde_json::Value>,
    /// Whether it ended.
    pub ended: bool,
}

/// Replays the reader whose log is `log` alone. `read` is what Core read
/// from it, in order.
///
/// # Errors
///
/// When the log is no reader's that the replay runs.
///
/// # Panics
///
/// When the code under test panics where the recording holds no contained
/// panic, which stops the replay there.
pub fn replay_reader(log: Log, read: &[serde_json::Value]) -> Result<ReaderReplayed, String> {
    let process = Rc::new(Process::of(log));
    let origin = origin_of(process.id).ok_or_else(|| format!("{} is no reader", process.id))?;
    let start = process
        .start()
        .ok_or("its log holds no process line")?
        .clone();
    let judge = Rc::new(RefCell::new(Judge::default()));
    let world = Rc::new(RefCell::new(World::new(
        Rc::clone(&process),
        Rc::clone(&judge),
    )));
    // What becomes of each of its own hand-offs, as the whole replay's table
    // says; Core's messages are taken from their `receive` lines, with no
    // Core's log to hold them against.
    let runs = |_, place| world.borrow().runs_line(place);
    let deliveries = Deliveries::of_part(std::slice::from_ref(&process), runs);
    for (at, delivery) in deliveries.each() {
        if let (At::Line(..), Delivery::Broken(why)) = (at, delivery) {
            judge.borrow_mut().wrong(
                &process.id,
                format_args!("the hand-off at {at:?} is broken: {why:?}"),
            );
        }
    }
    world.borrow_mut().deliver(Rc::new(deliveries));
    let mut reader: Option<Reader> = None;
    let mut written = Vec::new();
    for turn in turns(std::slice::from_ref(&process)) {
        let at = (turn.thread, turn.place);
        let (Some(thread), Some(line)) = (
            process.threads.get(&turn.thread),
            process.lines.get(turn.place),
        ) else {
            continue;
        };
        let Role::Reader(ran) = thread.role else {
            continue;
        };
        let made: Written = match (&mut reader, ran, &line.kind) {
            (None, ReaderThread::Root, Kind::Thread(_)) => {
                let Some((started, made)) = Reader::start(&start, origin, (&world, false), at)
                else {
                    return Err(format!("its log starts as no reader's: {start:?}"));
                };
                reader = Some(started);
                made
            }
            (Some(reader), ran, kind) => reader.turn((ran, kind), at),
            (None, _, _) => {
                world
                    .borrow()
                    .wrong("a turn of a reader the replay never started");
                Vec::new()
            }
        };
        written.extend(made.into_iter().map(|(_, content, _)| content));
    }
    if let Some(reader) = &mut reader {
        reader.end_registrations();
    }
    {
        let world = world.borrow();
        world.every_line_used();
        for (place, (replayed, recorded)) in written.iter().zip(read).enumerate() {
            if replayed != recorded {
                world.differs(format_args!(
                    "a message to Core at place {} differs: replayed {replayed}, read {recorded}",
                    place.saturating_add(1)
                ));
            }
        }
        if written.len() != read.len() {
            world.differs(format_args!(
                "the replay wrote Core {} messages, and Core read {}",
                written.len(),
                read.len()
            ));
        }
    }
    let ended = reader.as_ref().is_some_and(Reader::ended);
    let judge = std::mem::take(&mut *judge.borrow_mut());
    Ok(ReaderReplayed {
        judge,
        written,
        ended,
    })
}
