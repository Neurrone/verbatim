//! One reader's log replayed alone, for a test that runs a real reader
//! against a stand-in Core on real pipes: each turn of its threads in its
//! recorded order, as the whole replay runs them, Core's messages taken as
//! its `receive` lines hold them, and what it wrote held against what the
//! stand-in read, in order.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::Kind;
use verbatim_recording::load::Log;

use crate::judge::Judge;
use crate::reader::{Reader, RecordedEnd, Written};
use crate::recording::{Process, Role};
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
/// from it, in order, and `code` its process's exit code, as Core would
/// have read them.
///
/// # Errors
///
/// When the log is no reader's that the replay runs.
///
/// # Panics
///
/// When the code under test panics where the recording holds no contained
/// panic, which stops the replay there.
pub fn replay_reader(
    log: Log,
    read: &[serde_json::Value],
    code: Option<u32>,
) -> Result<ReaderReplayed, String> {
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
        let made: Written = match (&mut reader, thread.role, &line.kind) {
            (None, Role::Root, Kind::Thread(_)) => {
                let Some((started, made)) =
                    Reader::start(&start, origin, (&world, RecordedEnd::of(code), false), at)
                else {
                    return Err(format!("its log starts as no reader's: {start:?}"));
                };
                reader = Some(started);
                made
            }
            (Some(reader), role, kind) => turned(reader, (role, kind), at),
            (None, _, _) => {
                world
                    .borrow()
                    .miss("a turn of a reader the replay never started");
                Vec::new()
            }
        };
        written.extend(made.into_iter().map(|(_, content, _)| content));
    }
    {
        let world = world.borrow();
        world.unmade_deeds();
        world.undelivered();
        world.unreached_failures();
        for (place, (replayed, recorded)) in written.iter().zip(read).enumerate() {
            if replayed != recorded {
                world.departure(format_args!(
                    "a message to Core at place {} differs: replayed {replayed}, read {recorded}",
                    place.saturating_add(1)
                ));
            }
        }
        if written.len() != read.len() {
            world.departure(format_args!(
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

/// Runs one turn of `reader`'s, begun by the line of kind `kind` at `at` on
/// a thread of `role`, Core's messages taken as its `receive` lines hold
/// them, and says what it wrote to Core.
pub(crate) fn turned(
    reader: &mut Reader,
    (role, kind): (Role, &Kind),
    at: (ThreadNo, usize),
) -> Written {
    match (role, kind) {
        (_, Kind::Receive(receive)) => return reader.read(at, receive.item.text().as_bytes()),
        (Role::Root, kind) => return reader.main(at, kind),
        (Role::Worker(worker), _) => reader.work(at, worker),
        (Role::Registration, _) => reader.register(at),
        (Role::Callbacks, _) => reader.callback(at),
        (Role::Core | Role::World, _) => {}
    }
    Vec::new()
}
