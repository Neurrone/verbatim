//! Finalizing a recording's logs: the lines it adds, and which readers' logs
//! are whole.

use super::{
    clock_line, core_id, empty, json, kinds, line, log_text, opened_with, outpost_id, pipe,
};
use crate::finalize::{Recorded, finalize, judge_readers};
use crate::ids::{Dir, LogId};
use crate::line::{Exit, Kind, Line, Receive, Sent, StopWhy, Stopped};
use crate::load::{Ending, load_log};

fn recorded(id: LogId, rest: Vec<Line>, short: Option<&str>) -> Recorded {
    let text = log_text(&opened_with(id, rest));
    Recorded {
        log: load_log(id, text.as_bytes(), &empty()).unwrap(),
        short: short.map(str::to_owned),
    }
}

/// A whole log gains its `end`; one that ends early a `cut` before it.
#[test]
fn finalizing_adds_a_logs_end_and_where_it_is_short_why() {
    let core = core_id(17);
    let whole = recorded(core, vec![clock_line(core, 1)], None);
    let log = finalize(whole.clone(), Exit::Unknown, 9);
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Unknown
        }
    );
    assert_eq!(kinds(&log)[2..], [(3, "clock"), (4, "end")]);
    let short = Recorded {
        short: Some("early".to_owned()),
        ..whole
    };
    let log = finalize(short, Exit::Code(5), 9);
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Code(5)
        }
    );
    assert_eq!(kinds(&log)[2..], [(3, "clock"), (4, "cut"), (5, "end")]);
}

/// A reader's log is judged by what its rest or its frames say where its Core
/// quit, and where its Core crashed by the messages that Core received from it
/// alone: whole where it holds the `send` of each.
#[test]
fn a_reader_of_a_crashed_core_is_whole_by_the_messages_that_core_received() {
    let (core, reader) = (core_id(1), outpost_id(2));
    let place = |at| pipe(reader, Dir::ToCore, at);
    let sends = |count: u32| {
        let send = |at| line(reader, 1, 2, Kind::Send(Sent::Pipe(place(at))));
        (1..=count).map(send).collect::<Vec<_>>()
    };
    let quit = line(core, 1, 9, Kind::Stopped(Stopped { why: StopWhy::Quit }));
    let judged = |core_short, crashed: bool, sent, reader_short| {
        let received = |at: u32| {
            let item = json(&"pong".into());
            line(
                core,
                1,
                5,
                Kind::Receive(Receive {
                    at: place(at),
                    item,
                }),
            )
        };
        let mut lines: Vec<Line> = (1..=2).map(received).collect();
        lines.extend((!crashed).then(|| quit.clone()));
        let mut logs = [
            recorded(reader, sends(sent), reader_short),
            recorded(core, lines, core_short),
        ];
        judge_readers(&mut logs);
        logs[0].short.clone()
    };
    let stale = Some("it ends at 8");
    assert_eq!(judged(None, false, 1, stale).as_deref(), stale);
    assert_eq!(judged(None, false, 1, None), None);
    assert_eq!(judged(None, true, 2, stale), None);
    assert_eq!(judged(None, true, 3, None), None);
    let lacks = "its Core crashed, having received its message 2, which it lacks";
    assert_eq!(judged(None, true, 1, None).as_deref(), Some(lacks));
    let unproven = "its Core crashed, and that Core's log ends early";
    assert_eq!(judged(stale, true, 2, None).as_deref(), Some(unproven));
}
