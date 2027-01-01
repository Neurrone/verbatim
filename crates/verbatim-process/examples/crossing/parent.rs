//! The parent: Core.

use std::convert::Infallible;
use std::io;
use std::os::windows::io::OwnedHandle;
use std::path::Path;
use std::time::Duration;

use verbatim_pipes::link::{PipeWriter, RootPort, Woke};
use verbatim_pipes::overlapped::{Completions, End, Flow, Port, Wakes as _, pipe};
use verbatim_pipes::port_queue::Poster;
use verbatim_pipes::transport::{EVENT_PIPE_BUFFER, PortReader, Reading};
use verbatim_process::{ChildEnds, ChildSpec, launch_with_ends};
use verbatim_win32::scheduling::ThreadPriority;

use crate::child::{named, set_priority};
use crate::floor::{FloorReader, FloorWriter, READ_KEY, WRITE_KEY};
use crate::report::report;
use crate::{Kind, Message, Settings, Shape, end_writer, fail, joined, send, ticks};

/// One round's stamps, in ticks.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Round {
    /// When the producer had the event to tell of.
    pub(super) tell_made: i64,
    /// Just before the tell's write: `tell_made` in the floor shape, whose
    /// producer writes it itself.
    pub(super) tell_write: i64,
    /// When the relay had the tell; 0 in the shapes with no relay.
    pub(super) tell_relay: i64,
    pub(super) tell_take: i64,
    pub(super) request_write: i64,
    pub(super) request_read: i64,
    pub(super) answer_write: i64,
    pub(super) answer_relay: i64,
    pub(super) answer_take: i64,
}

/// What Core does with each message: a tell is asked about at once, an
/// answer ends the round. Returns whether every round has ended.
struct Core {
    rounds: Vec<Round>,
    total: usize,
    answered: usize,
}

impl Core {
    fn new(total: usize) -> Self {
        Self {
            rounds: vec![Round::default(); total],
            total,
            answered: 0,
        }
    }

    /// Takes `message`, which the relay had at `relayed` (0 without one),
    /// and returns the request to send for a tell.
    fn take(&mut self, message: Message, relayed: i64) -> Option<Message> {
        let taken = ticks();
        let round = usize::try_from(message.round).expect("a round number");
        assert!(round < self.total, "a round within the run");
        let record = &mut self.rounds[round];
        match message.kind {
            Kind::Tell => {
                assert_eq!(round, self.answered, "tells come one round at a time");
                record.tell_made = message.stamps[0];
                record.tell_write = message.stamps[1];
                record.tell_relay = relayed;
                record.tell_take = taken;
                record.request_write = ticks();
                Some(Message {
                    kind: Kind::Request,
                    round: message.round,
                    stamps: [0, 0],
                })
            }
            Kind::Answer => {
                assert_eq!(round, self.answered, "the answer of the round asked");
                record.request_read = message.stamps[0];
                record.answer_write = message.stamps[1];
                record.answer_relay = relayed;
                record.answer_take = taken;
                self.answered += 1;
                None
            }
            Kind::Request => panic!("a child sends no request"),
        }
    }

    fn done(&self) -> bool {
        self.answered == self.total
    }
}

pub(super) fn parent(settings: &Settings) {
    let total = settings.warmup + settings.rounds;
    let (to_child, commands) = pipe(Flow::Outbound, EVENT_PIPE_BUFFER, End::Overlapped)
        .unwrap_or_else(|error| fail(&format!("the command pipe: {error}")));
    let (from_child, messages) = pipe(Flow::Inbound, EVENT_PIPE_BUFFER, End::Overlapped)
        .unwrap_or_else(|error| fail(&format!("the message pipe: {error}")));
    let exe = std::env::current_exe().unwrap_or_else(|error| fail(&format!("this exe: {error}")));
    let handed = settings.clone();
    let arguments = move |pipe_in: usize, pipe_out: usize| {
        format!(
            "--child --shape {} --rounds {} --warmup {} --interval-us {} --bytes {} --pipe-in {pipe_in} --pipe-out {pipe_out}",
            handed.shape.name(),
            handed.rounds,
            handed.warmup,
            handed.interval_us,
            handed.bytes,
        )
        .into()
    };
    let child = launch_with_ends(
        &ChildSpec {
            exe: &exe,
            arguments: &arguments,
            log_name: &verbatim_process_record::log::ProcessName::outpost(
                std::num::NonZeroU64::MIN,
            ),
        },
        ChildEnds { commands, messages },
    )
    .unwrap_or_else(|error| fail(&format!("launching the child: {error}")));
    if !settings.core_normal {
        set_priority(ThreadPriority::Highest);
    }
    let mut core = Core::new(total);
    match settings.shape {
        Shape::Floor => floor_core(settings, &mut core, to_child, from_child),
        Shape::Direct => direct_core(settings, &mut core, to_child, from_child),
        Shape::Relay => relay_core(settings, &mut core, to_child, from_child),
    }
    if !child.wait_for_exit(Duration::from_secs(10)) {
        fail("the child did not exit");
    }
    let exited = child.exit();
    if !matches!(exited, verbatim_process::ExitRead::Exited(0)) {
        fail(&format!(
            "the child exited with {exited:?}; its log is {}",
            verbatim_process_record::launch_logs::launch_log_dir(
                exe.parent().unwrap_or(Path::new("."))
            )
            .join("crossing-child.log")
            .display()
        ));
    }
    report(settings, &core.rounds[settings.warmup..]);
}

fn floor_core(
    settings: &Settings,
    core: &mut Core,
    to_child: OwnedHandle,
    from_child: OwnedHandle,
) {
    let bytes = settings.bytes;
    let port = Port::new().unwrap_or_else(|error| fail(&format!("a port: {error}")));
    let mut reader = FloorReader::new(
        port.associate(from_child, READ_KEY)
            .unwrap_or_else(|error| fail(&format!("associating: {error}"))),
        bytes,
    );
    let writer = FloorWriter::new(
        port.associate(to_child, WRITE_KEY)
            .unwrap_or_else(|error| fail(&format!("associating: {error}"))),
    );
    let finished = std::cell::Cell::new(false);
    let mut handle = |message: Message| {
        if let Some(request) = core.take(message, 0) {
            writer.write(&request, bytes);
        }
        finished.set(core.done());
    };
    let mut completions = Completions::with_capacity(8);
    let mut open = reader.take(None, bytes, &mut handle);
    while open && !finished.get() {
        port.wait(&mut completions, None)
            .unwrap_or_else(|error| fail(&format!("waiting: {error}")));
        for completion in completions.iter() {
            match completion.key {
                READ_KEY => open = reader.take(Some(&completion), bytes, &mut handle),
                WRITE_KEY => writer.complete(&completion),
                other => fail(&format!("a completion with key {other}")),
            }
        }
    }
    assert!(core.done(), "every round ended before the child's pipe");
    // Dropping the command pipe's end ends the child's reading, and so the
    // child. The read in flight on the child's pipe ends as the child exits.
    let FloorWriter { file, slot } = writer;
    drop(file);
    drop(slot);
    while reader.take_end(&port, &mut completions, bytes) {}
}

fn direct_core(
    settings: &Settings,
    core: &mut Core,
    to_child: OwnedHandle,
    from_child: OwnedHandle,
) {
    let bytes = settings.bytes;
    let mut port =
        RootPort::<Infallible>::new().unwrap_or_else(|error| fail(&format!("a port: {error}")));
    let mut reader = PortReader::new(joined(&mut port, from_child));
    let mut writer = PipeWriter::new(joined(&mut port, to_child));
    port.queue()
        .wake(reader.file())
        .unwrap_or_else(|error| fail(&format!("starting the read: {error}")));
    loop {
        let completion = match port
            .wait(None)
            .unwrap_or_else(|error| fail(&format!("waiting: {error}")))
        {
            Woke::Io(completion) => completion,
            Woke::Item(never) => match never {},
            Woke::Due => fail("a wait with no timeout ran out"),
        };
        if writer.owns(&completion) {
            writer
                .complete(&completion)
                .unwrap_or_else(|error| fail(&format!("a write: {error}")));
            continue;
        }
        let reading = reader.take(&completion, port.queue(), |parts| {
            let message = Message::parse(parts.without_raw()?, bytes);
            if let Some(request) = core.take(message, 0) {
                send(&mut writer, &request, bytes);
            }
            if core.done() {
                // The child's command pipe ends once nothing is in flight,
                // which ends the child.
                writer.close();
            }
            Ok(())
        });
        if let Reading::Ended(ended) = reading {
            ended.unwrap_or_else(|error| fail(&format!("reading the child: {error}")));
            assert!(core.done(), "the child ended before the last round");
            return;
        }
    }
}

/// What the relay posts to Core: a frame's body and when the relay had it.
struct Relayed {
    body: Vec<u8>,
    at: i64,
}

fn relay_core(
    settings: &Settings,
    core: &mut Core,
    to_child: OwnedHandle,
    from_child: OwnedHandle,
) {
    let bytes = settings.bytes;
    let mut port = RootPort::<Option<Relayed>>::new()
        .unwrap_or_else(|error| fail(&format!("Core's port: {error}")));
    let mut writer = PipeWriter::new(joined(&mut port, to_child));
    let inbox = port.inbox();
    let relay = named("crossing-relay", move || relay(from_child, &inbox));
    while !core.done() {
        match port
            .wait(None)
            .unwrap_or_else(|error| fail(&format!("waiting: {error}")))
        {
            Woke::Item(None) => fail("the child's pipe ended before the last round"),
            Woke::Item(Some(relayed)) => {
                let message = Message::parse(&relayed.body, bytes);
                if let Some(request) = core.take(message, relayed.at) {
                    send(&mut writer, &request, bytes);
                }
            }
            Woke::Io(completion) => writer
                .complete(&completion)
                .unwrap_or_else(|error| fail(&format!("a write: {error}"))),
            Woke::Due => fail("a wait with no timeout ran out"),
        }
    }
    end_writer(&mut port, writer);
    relay.join().unwrap_or_else(|_| fail("the relay panicked"));
}

/// Core's I/O thread: posts each frame of the child's pipe to `inbox`, then
/// none as the pipe ends.
fn relay(from_child: OwnedHandle, inbox: &Poster<Option<Relayed>>) {
    set_priority(ThreadPriority::Highest);
    let mut port = RootPort::<Infallible>::new()
        .unwrap_or_else(|error| fail(&format!("the relay's port: {error}")));
    let mut reader = PortReader::new(joined(&mut port, from_child));
    port.queue()
        .wake(reader.file())
        .unwrap_or_else(|error| fail(&format!("starting the read: {error}")));
    loop {
        let completion = match port
            .wait(None)
            .unwrap_or_else(|error| fail(&format!("waiting: {error}")))
        {
            Woke::Io(completion) => completion,
            Woke::Item(never) => match never {},
            Woke::Due => fail("a wait with no timeout ran out"),
        };
        let taken = reader.take(&completion, port.queue(), |parts| {
            let at = ticks();
            let body = parts.without_raw()?.to_vec();
            inbox
                .post(Some(Relayed { body, at }))
                .map_err(|_gone| io::Error::other("Core has gone"))
        });
        if let Reading::Ended(ended) = taken {
            ended.unwrap_or_else(|error| fail(&format!("reading the child: {error}")));
            // Core has gone where the last round was over.
            let _core_has_gone = inbox.post(None);
            return;
        }
    }
}
