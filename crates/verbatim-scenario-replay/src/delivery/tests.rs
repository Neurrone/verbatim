//! [`deliver`], cell by cell.

use verbatim_windows_calls::api::route::Route;

use super::{Delivery, Ends, Seen, Why, deliver};

const SEEN: [Seen; 5] = [
    Seen::Run,
    Seen::Unrun,
    Seen::Lost,
    Seen::Skipped,
    Seen::Absent,
];

/// What a hand-off on a pipe becomes, by its taking (rows) and its sending
/// (columns, in [`SEEN`]'s order), its receiver's log open.
const ON_A_PIPE: [(Seen, [Delivery; 5]); 5] = {
    use Delivery::{Broken, Held, InFlight, Recorded, Remade, Unknowable};
    const UNSENT: Delivery = Broken(Why::TakenUnsent);
    const UNSEEN: Delivery = Broken(Why::Unseen);
    const SKIPPED: Delivery = Broken(Why::Skipped);
    [
        (Seen::Run, [Remade, Recorded, Recorded, UNSENT, UNSENT]),
        (Seen::Unrun, [Held, Held, Held, Held, Held]),
        (
            Seen::Lost,
            [Unknowable, Unknowable, Unknowable, Unknowable, Unknowable],
        ),
        (Seen::Skipped, [SKIPPED, SKIPPED, SKIPPED, SKIPPED, SKIPPED]),
        (Seen::Absent, [InFlight, InFlight, UNSEEN, UNSEEN, UNSEEN]),
    ]
};

#[test]
fn each_cell_of_a_pipes_hand_off_is_as_its_table_says() {
    for route in [Route::CoreToReader, Route::ReaderToCore] {
        for (taken, row) in ON_A_PIPE {
            for (sent, expected) in SEEN.into_iter().zip(row) {
                let got = deliver(Some(route), sent, taken, Ends::Open);
                assert_eq!(got, expected, "{route:?}, sent {sent:?}, taken {taken:?}");
            }
        }
    }
}

#[test]
fn a_hand_off_never_taken_is_by_how_its_receiver_ended() {
    let sent = [Seen::Run, Seen::Unrun];
    for route in Route::ALL.map(Some).into_iter().chain([None]) {
        let piped = matches!(route, Some(Route::CoreToReader | Route::ReaderToCore));
        for sent in sent {
            let ended = deliver(route, sent, Seen::Absent, Ends::Ended);
            assert_eq!(ended, Delivery::NeverTaken(Why::ReceiverEnded), "{route:?}");
            let open = deliver(route, sent, Seen::Absent, Ends::Open);
            assert_eq!(open, Delivery::InFlight, "{route:?}");
            let closed = deliver(route, sent, Seen::Absent, Ends::Closed);
            let expected = if piped {
                Delivery::NeverTaken(Why::PipeClosed)
            } else {
                Delivery::Broken(Why::NotOnRoute)
            };
            assert_eq!(closed, expected, "{route:?}");
        }
    }
}

#[test]
fn every_other_cell_is_the_same_on_every_route() {
    for route in Route::ALL.map(Some).into_iter().chain([None]) {
        for (taken, row) in ON_A_PIPE {
            for (sent, expected) in SEEN.into_iter().zip(row) {
                for ends in [Ends::Ended, Ends::Open, Ends::Closed] {
                    if taken == Seen::Absent && matches!(sent, Seen::Run | Seen::Unrun) {
                        continue;
                    }
                    let got = deliver(route, sent, taken, ends);
                    assert_eq!(got, expected, "{route:?}, {sent:?}, {taken:?}, {ends:?}");
                }
            }
        }
    }
}

#[test]
fn only_a_broken_hand_off_is_missed() {
    assert!(Delivery::Broken(Why::Skipped).missed());
    for quiet in [
        Delivery::Held,
        Delivery::Remade,
        Delivery::Recorded,
        Delivery::InFlight,
        Delivery::NeverTaken(Why::PipeClosed),
        Delivery::Unknowable,
    ] {
        assert!(!quiet.missed(), "{quiet:?}");
    }
}
