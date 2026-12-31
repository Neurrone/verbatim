//! A reader's checkpoints as its live shell writes them: none asked of the
//! root while none is due, none written at a turn that is not quiet, a
//! failed attempt not made again at the next turn, and a quiet turn's root
//! part naming each worker holding its lease and the registrations, whose
//! parts follow it and make it whole. A registrar that panicked writes no
//! part at its item.

use std::cell::Cell;
use std::io::Write as _;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::mpsc;
use std::time::Duration;
use verbatim_recording::recorder::testing::TestLines as _;

use verbatim_log::LineKind;
use verbatim_process::link::encode;
use verbatim_process::overlapped::{End, Flow, pipe};
use verbatim_process::transport::BlockingWriter;
use verbatim_protocol::peer::fixtures::{ask, request};
use verbatim_protocol::peer::message::{ListenerAsk, ToListener};
use verbatim_protocol::peer::{FromListener, ProcessKey, ProcessRun};
use verbatim_reader_rules::crew::WorkerId;
use verbatim_reader_rules::reader::Effect;
use verbatim_reader_rules::registration::Asked;
use verbatim_reader_rules::saved::{NotQuiet, RootPart, Saved, Saves, Unsaved};
use verbatim_reader_rules::shell::{self, Left, Waits};
use verbatim_reader_rules::worker::Outcome;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Checkpoint, Kind, Part, PartName, Sent, Take};
use verbatim_recording::load::{Log, usable};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::{Carrier, Checkpoints, Parts as _, Window, carrier};
use verbatim_test_log::logged;

use super::super::Shell;
use super::super::tests::{Core, first_read, shell_and_core, shell_over};

/// A listener's log in memory whose sink's window is 64 KiB.
fn memory() -> &'static Memory {
    let memory = Memory::windowed(
        LogId::Reader {
            role: ReaderRole::Listener,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        },
        Window::Bytes(NonZeroU64::new(64 << 10).expect("not zero")),
    )
    .expect("a memory recorder");
    Box::leak(Box::new(memory))
}

/// A listener's shell over pipes no Core reads, recording to `memory`.
fn shell(memory: &'static Memory) -> Shell<FromListener> {
    let (_core_writes, commands) = pipe(Flow::Outbound, 0, End::Overlapped).expect("a pipe");
    let (_core_reads, messages) = pipe(Flow::Inbound, 0, End::Overlapped).expect("a pipe");
    shell_over((commands, messages), memory.recorder)
}

/// Writes lines until a checkpoint is due.
fn fill(memory: &Memory) {
    loop {
        match Carrier::<carrier::Part>::of(memory.recorder).due() {
            Checkpoints::Counting(_) => memory.recorder.clock(1),
            Checkpoints::Due(due) => break due.later(),
            Checkpoints::Never => panic!("no checkpoint will be due"),
        }
    }
}

/// Whether a checkpoint is due, the token put off.
fn due(memory: &Memory) -> bool {
    match Carrier::<carrier::Part>::of(memory.recorder).due() {
        Checkpoints::Due(due) => {
            due.later();
            true
        }
        Checkpoints::Counting(_) | Checkpoints::Never => false,
    }
}

/// A root giving `saved` when quiet, or not quiet, counting the times it
/// is asked.
struct Saving {
    saved: Option<&'static str>,
    asked: Cell<u32>,
}

impl Saving {
    const fn new(saved: Option<&'static str>) -> Self {
        Self {
            saved,
            asked: Cell::new(0),
        }
    }
}

impl Saves for Saving {
    fn saved(&self) -> Result<Result<Saved, Unsaved>, NotQuiet> {
        self.asked.set(self.asked.get() + 1);
        self.saved
            .map(|text| Ok(Saved::from_text(text.to_owned())))
            .ok_or(NotQuiet::Job)
    }
}

/// The defects `run` logs.
fn defects(run: impl FnOnce()) -> Vec<String> {
    let ((), mut lines) = logged(run);
    lines.retain(|line| line.kind == LineKind::Defect);
    lines.into_iter().map(|line| line.message).collect()
}

/// The checkpoint lines of `log`, with their numbers.
fn parts(log: &Log) -> Vec<(NonZeroU64, Checkpoint)> {
    log.lines
        .iter()
        .filter_map(|line| {
            if let Kind::Checkpoint(checkpoint) = &line.line.kind {
                Some((line.n, checkpoint.clone()))
            } else {
                None
            }
        })
        .collect()
}

/// A failed attempt, a saved form that is not JSON, logs one defect and
/// starts the count again, so the next turn asks the root nothing and logs
/// nothing: a failure retried at every turn once woke the next turn by its
/// own error sound.
#[test]
fn a_failed_attempt_is_not_made_again_at_the_next_turn() {
    std::thread::spawn(|| {
        let memory = memory();
        let mut shell = shell(memory);
        let failing = Saving::new(Some("not JSON"));
        fill(memory);
        let logged = defects(|| shell.between(&failing));
        assert_eq!(logged.len(), 1, "{logged:?}");
        assert_eq!(failing.asked.get(), 1);
        let logged = defects(|| shell.between(&failing));
        assert_eq!(logged, Vec::<String>::new());
        assert_eq!(failing.asked.get(), 1, "the next turn asks nothing");
        assert!(!due(memory), "the count started again");
        assert_eq!(parts(&memory.log().expect("the log loads")), []);
    })
    .join()
    .expect("the test's thread");
}

/// Waits until the registration thread has made everything queued before.
fn registrations_settled() {
    let (done, settled) = mpsc::channel();
    verbatim_uia::Registration::run_queued(Box::new(move |_| {
        let _ = done.send(());
    }))
    .expect("the registration thread");
    settled
        .recv_timeout(Duration::from_secs(10))
        .expect("the registration thread made what was queued");
}

/// The `send` and `take` lines of `log`.
fn hand_offs(log: &Log) -> usize {
    log.lines
        .iter()
        .filter(|line| {
            matches!(
                line.line.kind,
                Kind::Send(Sent::Hand { .. }) | Kind::Take(Take::Line(_))
            )
        })
        .count()
}

/// While none is due the root is asked nothing; a turn that is not quiet
/// writes nothing and keeps it due; a quiet turn writes the root part with
/// the root's saved form and the shell's facts, the places of the next message each
/// way, here after one of Core's and two of the reader's, naming the worker holding
/// its lease and the registrations, not the abandoned worker. Each named
/// thread writes its part after it at its unstamped item, so the
/// checkpoint is whole, and the items wrote no `send` or `take` line.
#[test]
fn a_quiet_turn_writes_a_whole_checkpoint() {
    std::thread::spawn(|| {
        let memory = memory();
        let (
            mut shell,
            Core {
                writes,
                reads: _reads,
            },
        ) = shell_and_core(memory.recorder);
        let (held, abandoned) = (WorkerId::mint(1), WorkerId::mint(2));
        let by = Carrier::<carrier::Start>::of(memory.recorder);
        let makes = |shell: &mut _, effects| {
            shell::make(shell, effects, &by, &mut Left::default()).expect("it does each");
        };
        let abandons = Effect::Abandon(abandoned);
        makes(
            &mut shell,
            vec![Effect::Start(held), Effect::Start(abandoned), abandons],
        );
        let ping = ToListener::Ask(ask(1, ListenerAsk::Ping));
        let mut core = BlockingWriter::new(writes).expect("a writer");
        core.write_all(&encode(&ping).expect("framed"))
            .expect("written");
        assert_eq!(first_read(&mut shell).left(), 1);
        let process = || {
            Effect::Send(FromListener::Process(ProcessKey::Run(ProcessRun {
                pid: verbatim_model::Pid::of::<7>(),
                created: 1,
            })))
        };
        makes(&mut shell, vec![process(), process()]);
        let quiet = Saving::new(Some(r#"{"listener":1}"#));
        shell.between(&quiet);
        assert_eq!(quiet.asked.get(), 0, "none is due");
        fill(memory);
        let busy = Saving::new(None);
        shell.between(&busy);
        assert_eq!(busy.asked.get(), 1);
        assert!(due(memory), "put off, it stays due");
        let before = hand_offs(&memory.log().expect("the log loads"));
        shell.between(&quiet);
        // Each worker takes its end after its item.
        let ends = [held, abandoned].map(|id| Effect::End(id, Outcome::Done));
        makes(&mut shell, ends.into());
        for ended in std::mem::take(&mut shell.ended) {
            ended.into_thread().join().expect("the worker ends");
        }
        registrations_settled();
        let log = memory.log().expect("the log loads");
        let written = parts(&log);
        let Some((
            root,
            Checkpoint {
                part:
                    Part::Root {
                        parts: named,
                        state,
                        ..
                    },
                ..
            },
        )) = written.first()
        else {
            panic!("a root part first: {written:?}");
        };
        assert_eq!(
            named,
            &[PartName::Worker { worker: 1 }, PartName::Registrations]
        );
        let read: RootPart<'_> = serde_json::from_str(state.text()).expect("the state reads");
        assert_eq!(read.saved().as_str(), r#"{"listener":1}"#);
        assert_eq!((read.shell.received.get(), read.shell.sent.get()), (2, 3));
        let mut each: Vec<_> = written
            .iter()
            .filter_map(|(_, checkpoint)| checkpoint.part.name())
            .collect();
        each.sort();
        assert_eq!(each, *named);
        assert_eq!(usable(&log, *root), Ok(()));
        // The two ends' `send` and `take` lines alone.
        assert_eq!(hand_offs(&log) - before, 4, "the items wrote none");
    })
    .join()
    .expect("the test's thread");
}

/// A registrar whose item panicked writes no part at its checkpoint item,
/// which leaves its checkpoint not whole; the item holds nothing once made.
#[test]
fn a_registrar_that_panicked_writes_no_part() {
    std::thread::spawn(|| {
        let memory = memory();
        let mut shell = shell(memory);
        let id = shell.process.registering.id();
        let fault = verbatim_faults::arm(
            verbatim_faults::Fault::RegistrationItemPanics,
            move |of: &u64| *of == id,
            1,
        );
        shell.process.registering.ask(
            Asked::unregister(request(1)),
            &Carrier::<carrier::Start>::of(memory.recorder),
        );
        registrations_settled();
        drop(fault);
        fill(memory);
        shell.between(&Saving::new(Some("{}")));
        registrations_settled();
        let log = memory.log().expect("the log loads");
        let written = parts(&log);
        let [(root, _)] = written.as_slice() else {
            panic!("the root part alone: {written:?}");
        };
        assert_eq!(
            usable(&log, *root),
            Err(verbatim_recording::load::Unusable::PartMissing(
                PartName::Registrations
            ))
        );
    })
    .join()
    .expect("the test's thread");
}
