//! The children by themselves, with no reducer behind them.

use std::sync::mpsc::channel;

use verbatim_model::Pid;
use verbatim_protocol::peer::fixtures::{RUN, TRACE, request};
use verbatim_protocol::peer::{PeerGeneration, Time};

use super::{Deadline, LaunchTicket, Links, Opened};
use crate::machinery::jobs::tickets::{Due, Timed, Timers};
use crate::machinery::requests::{Pair, RunRequests};

/// The one child's generation.
fn generation() -> PeerGeneration {
    PeerGeneration(request(1))
}

fn due(timers: &mut Timers) -> Due {
    timers.at(Time(9), Timed::Start(generation()))
}

fn deadline(timers: &mut Timers) -> Deadline {
    Deadline {
        at: Time(9),
        _timer: due(timers),
    }
}

/// Tells `links` that the child's process runs, and says whether that was news.
fn launched(links: &mut Links) -> bool {
    let open = LaunchTicket::new(generation()).launched(|_| {});
    let first = |peer, _: &_, up_by| {
        let ping = (request(2), Pair::of(peer).ping());
        RunRequests::of(generation(), ping, up_by, (TRACE, Time(0))).0
    };
    links.launched(open, Pid::of::<7>(), first).is_ok()
}

/// Tells `links` that the child answered, and says whether that was news.
fn answered(links: &mut Links, timers: &mut Timers) -> bool {
    links.answered(generation(), || due(timers)).is_some()
}

/// Checks that `news` is none of the child as it stands, and leaves it so.
fn late(links: &mut Links, news: impl FnOnce(&mut Links) -> bool) {
    let before = format!("{links:?}");
    assert!(!news(links), "it is no news of {before}");
    assert_eq!(format!("{links:?}"), before);
}

/// No type holds a child to its state at what is no news of it
/// (`Next::Unchanged`).
#[test]
fn late_news_leaves_a_child_in_the_state_it_was_in() {
    let mut timers = Timers::new(channel().0);
    let mut links = Links::default();

    let opening = deadline(&mut timers);
    links.open(RUN, generation(), timers.drops(), opening);
    late(&mut links, launched);
    late(&mut links, |links| answered(links, &mut timers));

    let opened = links.opened(generation(), || deadline(&mut timers));
    assert!(matches!(opened, Some(Opened::Launches)));
    late(&mut links, |links| answered(links, &mut timers));

    assert!(launched(&mut links));
    late(&mut links, launched);

    assert!(answered(&mut links, &mut timers));
    late(&mut links, launched);
    late(&mut links, |links| answered(links, &mut timers));

    let closed = links.closed(generation(), Time(3), || due(&mut timers));
    assert!(closed.is_some());
    late(&mut links, launched);
    late(&mut links, |links| answered(links, &mut timers));
}
