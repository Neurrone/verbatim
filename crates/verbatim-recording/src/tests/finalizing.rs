//! Finalizing a recording's logs: the lines it adds.

use super::{clock_line, core_id, empty, kinds, log_text, opened_with};
use crate::finalize::{Recorded, finalize};
use crate::ids::LogId;
use crate::line::{Exit, Line};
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

    let Recorded { log, short } = finalize(whole, Exit::Code(0), 9);
    assert_eq!(
        short.as_deref(),
        Some("its process ended with code 0, and no line says that it quit")
    );
    assert_eq!(kinds(&log)[2..], [(3, "clock"), (4, "cut"), (5, "end")]);
    let lines = log.lines.into_iter().map(|line| line.line).collect();
    load_sealed_log(core, log.header, None, lines, &empty()).unwrap();
}
