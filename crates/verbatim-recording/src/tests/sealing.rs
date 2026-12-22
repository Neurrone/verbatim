//! Sealing a recording: the order its logs' lines take, and what it refuses.

use std::num::{NonZeroU32, NonZeroU64};

use super::{
    core_id, empty, header, json, line, log_text, log_text_with, opening, outpost_id, pipe,
};
use crate::finalize::{Recorded, finalize};
use crate::ids::{Dir, LogId};
use crate::line::{Cut, Exit, Kind, Line, Receive, Sent, StopWhy, Stopped, VideoStart};
use crate::load::{Ending, Folder, Lacks, load_log};
use crate::seal::{SealError, seal};

/// Core's and an outpost's logs, where the outpost receives Core's message
/// at an earlier time than Core sent it, and answers.
fn exchange_lines(core_send_t: u64, outpost_receive_t: u64) -> (Vec<Line>, Vec<Line>) {
    let core = core_id(30);
    let outpost = outpost_id(31);
    let mut core_lines = opening(core);
    core_lines.extend([
        line(
            core,
            1,
            core_send_t,
            Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToChild, 1))),
        ),
        line(
            core,
            1,
            200,
            Kind::Receive(Receive {
                at: pipe(outpost, Dir::ToCore, 1),
                item: json(&"pong".into()),
            }),
        ),
    ]);
    let mut outpost_lines = opening(outpost);
    outpost_lines.extend([
        line(
            outpost,
            1,
            outpost_receive_t,
            Kind::Receive(Receive {
                at: pipe(outpost, Dir::ToChild, 1),
                item: json(&"ping".into()),
            }),
        ),
        line(
            outpost,
            1,
            150,
            Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToCore, 1))),
        ),
    ]);
    (core_lines, outpost_lines)
}

fn folder_of(logs: &[(LogId, &[Line])]) -> Folder {
    Folder {
        logs: logs
            .iter()
            .map(|(id, lines)| load_log(*id, log_text(lines).as_bytes(), &empty()).unwrap())
            .collect(),
    }
}

fn exchange(core_send_t: u64, outpost_receive_t: u64) -> Folder {
    let (core_lines, outpost_lines) = exchange_lines(core_send_t, outpost_receive_t);
    folder_of(&[(core_id(30), &core_lines), (outpost_id(31), &outpost_lines)])
}

#[test]
fn sealing_orders_by_the_pipes_before_the_clock() {
    let folder = exchange(100, 90);
    let sealed = seal(&folder, VideoStart::None).unwrap();
    let order: Vec<(String, &str)> = sealed
        .order
        .iter()
        .map(|&(log, at)| {
            let line = &folder.logs[log].lines[at].line;
            (line.p.to_string(), line.kind.name())
        })
        .collect();
    let names: Vec<(&str, &str)> = order.iter().map(|(p, kind)| (p.as_str(), *kind)).collect();
    assert_eq!(
        names,
        [
            ("core-30-1", "process"),
            ("core-30-1", "thread"),
            ("outpost-31-1-1", "process"),
            ("outpost-31-1-1", "thread"),
            ("core-30-1", "send"),
            ("outpost-31-1-1", "receive"),
            ("outpost-31-1-1", "send"),
            ("core-30-1", "receive"),
        ]
    );
    assert_eq!(sealed.unfinalized.len(), 2);
}

/// A message received whose sender's log lacks its `send` is refused where
/// that log holds a later one or is not cut, and accepted where it was cut or,
/// Core's, stopped before it, or where the sender was not recorded.
#[test]
fn sealing_refuses_a_send_missing_before_another_and_accepts_one_after_the_last() {
    let mut folder = exchange(100, 90);
    let sent = |line: &crate::load::Numbered| matches!(line.line.kind, Kind::Send(_));
    let at = folder.logs[0].lines.iter().position(sent).unwrap();
    let Kind::Send(Sent::Pipe(place)) = &mut folder.logs[0].lines[at].line.kind else {
        panic!("a pipe's send");
    };
    place.place = NonZeroU32::new(2).unwrap();
    let later = refusal(&folder);
    folder.logs[0].lines.remove(at);
    assert_eq!(refusal(&folder), later, "no line says that it was cut");
    let ended = folder.logs[0].ending;
    folder.logs[0].ending = Ending::Finalized { exit: Exit::RanOn };
    seal(&folder, VideoStart::None).unwrap();
    folder.logs[0].ending = ended;
    let last = folder.logs[0].lines.last_mut().unwrap();
    last.line.kind = Kind::Cut(Cut {
        why: "its rest was not saved".to_owned(),
    });
    seal(&folder, VideoStart::None).unwrap();
    folder.logs.remove(0);
    seal(&folder, VideoStart::None).unwrap();
    assert_eq!(
        later,
        format!(
            "outpost-31-1-1, line 3: a message received at {AT} that its sender's log never sent"
        )
    );
}

/// A reader's message sent before its log begins in mid-run is accepted, whether
/// the log holds a later one or none; one between two it holds is refused, and so
/// is Core's, which begins to record before any reader does. A reader's after its
/// log stopped is refused, since its rest is saved after Core's.
#[test]
fn sealing_accepts_a_reader_s_message_from_before_its_log_alone() {
    let lacks = Some(Lacks {
        first: NonZeroU64::new(3).unwrap(),
        count: 1,
    });
    let place = |n| pipe(outpost_id(31), Dir::ToCore, n);
    // The places of the messages the outpost's log sends, Core receiving the second.
    let sealed = |sent: &[u32], begins: Option<Lacks>| {
        let mut folder = exchange(100, 90);
        let received = folder.logs[0].lines.last_mut().unwrap();
        let Kind::Receive(receive) = &mut received.line.kind else {
            panic!("the pong received");
        };
        receive.at = place(2);
        let lines = &mut folder.logs[1].lines;
        let send = lines.pop().unwrap();
        for &n in sent {
            let mut send = send.clone();
            send.line.kind = Kind::Send(Sent::Pipe(place(n)));
            lines.push(send);
        }
        folder.logs[1].lacks = begins;
        seal(&folder, VideoStart::None).map(drop)
    };
    for sent in [&[][..], &[3]] {
        sealed(sent, lacks).unwrap();
        assert!(matches!(sealed(sent, None), Err(SealError::Unsent { .. })));
    }
    assert!(matches!(
        sealed(&[1, 3], lacks),
        Err(SealError::Unsent { .. })
    ));
    let mut stopped = exchange(100, 90);
    stopped.logs[1].lines.pop();
    stopped.logs[1].ending = Ending::Finalized { exit: Exit::RanOn };
    assert!(refusal(&stopped).contains("never sent"));
    let mut core_s = exchange(100, 90);
    core_s.logs[0].lines.remove(2);
    core_s.logs[0].lacks = lacks;
    assert!(refusal(&core_s).contains("never sent"));
}

/// The pipe place of the outpost's first message from Core, as a refusal
/// names it.
const AT: &str = "PipePlace { pipe: PipeId { child: Reader { role: Outpost, pid: 31, generation: 1, peer: 1 }, dir: ToChild }, place: 1 }";

/// Why sealing `folder` was refused, as the log tells it.
fn refusal(folder: &Folder) -> String {
    seal(folder, VideoStart::None)
        .expect_err("a refusal")
        .to_string()
}

#[test]
fn sealing_accepts_a_message_whose_sender_stopped_for_a_failure() {
    let (mut core_lines, outpost_lines) = exchange_lines(100, 90);
    // Core stopped recording before its send, and sent the message on.
    core_lines[2] = line(
        core_id(30),
        1,
        100,
        Kind::Stopped(Stopped {
            why: StopWhy::Failed("disk full".to_owned()),
        }),
    );
    core_lines.truncate(3);
    let mut folder = folder_of(&[(core_id(30), &core_lines), (outpost_id(31), &outpost_lines)]);
    let recorded = Recorded {
        log: folder.logs.remove(0),
        short: Some("its recorder failed: disk full".to_owned()),
    };
    folder
        .logs
        .insert(0, finalize(recorded, Exit::Unknown, 101).log);
    seal(&folder, VideoStart::None).unwrap();

    // A sender that quit sent nothing after its `stopped` line.
    core_lines[2] = line(
        core_id(30),
        1,
        100,
        Kind::Stopped(Stopped { why: StopWhy::Quit }),
    );
    let folder = folder_of(&[(core_id(30), &core_lines), (outpost_id(31), &outpost_lines)]);
    assert!(matches!(
        seal(&folder, VideoStart::None),
        Err(SealError::Unsent { .. })
    ));
}

#[test]
fn sealing_refuses_pipes_that_do_not_pair_and_orders_that_contradict() {
    let core = core_id(30);
    let outpost = outpost_id(31);
    let (core_lines, outpost_lines) = exchange_lines(100, 90);

    // Two sends at one place.
    let mut twice = core_lines.clone();
    twice.push(line(
        core,
        1,
        300,
        Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToChild, 1))),
    ));
    let folder = folder_of(&[(core, &twice), (outpost, &outpost_lines)]);
    assert_eq!(refusal(&folder), format!("two messages were sent at {AT}"));

    // Two receives at one place.
    let mut twice = outpost_lines.clone();
    twice.push(line(
        outpost,
        1,
        300,
        Kind::Receive(Receive {
            at: pipe(outpost, Dir::ToChild, 1),
            item: json(&"ping".into()),
        }),
    ));
    let folder = folder_of(&[(core, &core_lines), (outpost, &twice)]);
    assert_eq!(
        refusal(&folder),
        format!("two messages were received at {AT}")
    );

    // A send on the outpost's pipe written by another outpost.
    let stranger = outpost_id(32);
    let mut wrong = opening(stranger);
    wrong.push(line(
        stranger,
        1,
        5,
        Kind::Send(Sent::Pipe(pipe(outpost, Dir::ToCore, 2))),
    ));
    let folder = folder_of(&[
        (core, &core_lines),
        (outpost, &outpost_lines),
        (stranger, &wrong),
    ]);
    assert_eq!(
        refusal(&folder),
        "outpost-32-1-1, line 3: a pipe's line written by neither of its ends"
    );

    // Core receives the answer before it sends the question.
    let mut early = opening(core);
    early.push(core_lines[3].clone());
    early.push(core_lines[2].clone());
    let folder = folder_of(&[(core, &early), (outpost, &outpost_lines)]);
    assert_eq!(
        refusal(&folder),
        "the pipes' edges contradict the logs' own orders"
    );

    // A log made under another header.
    let mut other = header();
    other.commit = "def".to_owned();
    let text = log_text_with(&other, &outpost_lines);
    let folder = Folder {
        logs: vec![
            folder_of(&[(core, &core_lines)]).logs.remove(0),
            load_log(outpost, text.as_bytes(), &empty()).unwrap(),
        ],
    };
    assert_eq!(
        refusal(&folder),
        "outpost-31-1-1's header differs from the recording's"
    );

    assert_eq!(
        refusal(&Folder { logs: Vec::new() }),
        "the recording holds no log"
    );
}

/// A reader that ran as a recording began in mid-run is named by the message Core
/// told it so in, though it left no log.
#[test]
fn a_reader_core_wrote_to_was_started() {
    let mut folder = exchange(100, 90);
    folder.logs.retain(|log| log.id == core_id(30));
    let started = crate::finalize::started(folder.logs.iter());
    assert!(started.contains(&outpost_id(31)), "{started:?}");
}
