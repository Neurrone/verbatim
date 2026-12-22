//! Finalizing a recording's logs: the lines it adds.

use super::{clock_line, core_id, empty, kinds, log_text, opened_with};
use crate::finalize::{Recorded, finalize};
use crate::ids::LogId;
use crate::line::{Exit, Kind, Line, StopWhy, Stopped};
use crate::load::{Ending, load_log, load_sealed_log};

fn recorded(id: LogId, rest: Vec<Line>, short: Option<&str>) -> Recorded {
    let text = log_text(&opened_with(id, rest));
    Recorded {
        log: load_log(id, text.as_bytes(), &empty()).unwrap(),
        short: short.map(str::to_owned),
    }
}

/// A whole log gains its `end`; one that ends early a `cut` before it, and so
/// does a whole one whose process ended with code 0 and never said that it quit,
/// as when another program ends it, which a sealed recording's loader refuses
/// otherwise.
#[test]
fn finalizing_adds_a_logs_end_and_where_it_is_short_why() {
    let core = core_id(17);
    let whole = recorded(core, vec![clock_line(core, 1)], None);
    let log = finalize(whole.clone(), Exit::Unknown, 9).log;
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Unknown
        }
    );
    assert_eq!(kinds(&log)[2..], [(3, "clock"), (4, "end")]);
    let short = Recorded {
        short: Some("early".to_owned()),
        ..whole.clone()
    };
    let Recorded { log, short } = finalize(short, Exit::Code(5), 9);
    assert_eq!(short.as_deref(), Some("early"));
    assert_eq!(
        log.ending,
        Ending::Finalized {
            exit: Exit::Code(5)
        }
    );
    assert_eq!(kinds(&log)[2..], [(3, "clock"), (4, "cut"), (5, "end")]);

    let Recorded { log, short } = finalize(whole.clone(), Exit::Code(0), 9);
    assert_eq!(
        short.as_deref(),
        Some("its process ended with code 0, and no line says that it quit")
    );
    assert_eq!(kinds(&log)[2..], [(3, "clock"), (4, "cut"), (5, "end")]);
    let lines = log.lines.into_iter().map(|line| line.line).collect();
    load_sealed_log(core, log.header, None, lines, &empty()).unwrap();

    // One that ends at a stop is asked for no such line.
    let Recorded { log, short } = finalize(whole, Exit::RanOn, 9);
    assert_eq!(short, None);
    let ran_on = Ending::Finalized { exit: Exit::RanOn };
    assert_eq!(log.ending, ran_on);
    let lines = log.lines.into_iter().map(|line| line.line).collect();
    let sealed = load_sealed_log(core, log.header, None, lines, &empty()).unwrap();
    assert_eq!(sealed.ending, ran_on);
}

/// A process that quit as the recording was stopped ended with its log, and one
/// whose recorder failed ran on.
#[test]
fn a_stop_finds_a_process_that_quit_ended() {
    let core = core_id(17);
    let ended = |why| {
        let mut stopped = clock_line(core, 1);
        stopped.kind = Kind::Stopped(Stopped { why });
        let log = finalize(recorded(core, vec![stopped], None), Exit::RanOn, 9).log;
        let Ending::Finalized { exit } = log.ending else {
            panic!("it is finalized");
        };
        exit
    };
    assert_eq!(ended(StopWhy::Quit), Exit::Unknown);
    assert_eq!(ended(StopWhy::Failed("full".to_owned())), Exit::RanOn);
}
