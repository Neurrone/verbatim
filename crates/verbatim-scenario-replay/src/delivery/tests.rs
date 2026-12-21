//! [`deliver`], cell by cell.

use verbatim_windows_calls::api::route::Route;

use super::{Delivery, Ends, Seen, Why, deliver};

const SEEN: [Seen; 6] = [
    Seen::Run,
    Seen::Unrun,
    Seen::Unlined,
    Seen::Lost,
    Seen::Skipped,
    Seen::Absent,
];

/// What a hand-off on a pipe becomes, by its taking (rows) and its sending
/// (columns, in [`SEEN`]'s order), its receiver's log open.
const ON_A_PIPE: [(Seen, [Delivery; 6]); 6] = {
    use Delivery::{Broken, Held, InFlight, Recorded, Remade, Unknowable};
    const LINE: Delivery = Broken(Why::NotOnRoute);
    const UNSENT: Delivery = Broken(Why::TakenUnsent);
    const UNSEEN: Delivery = Broken(Why::Unseen);
    const SKIPPED: Delivery = Broken(Why::Skipped);
    [
        (
            Seen::Run,
            [Remade, Recorded, LINE, Recorded, UNSENT, UNSENT],
        ),
        (Seen::Unrun, [Held, Held, LINE, Held, Held, Held]),
        (Seen::Unlined, [LINE, LINE, LINE, LINE, LINE, LINE]),
        (
            Seen::Lost,
            [
                Unknowable, Unknowable, LINE, Unknowable, Unknowable, Unknowable,
            ],
        ),
        (
            Seen::Skipped,
            [SKIPPED, SKIPPED, LINE, SKIPPED, SKIPPED, SKIPPED],
        ),
        (
            Seen::Absent,
            [InFlight, InFlight, LINE, UNSEEN, UNSEEN, UNSEEN],
        ),
    ]
};

#[test]
fn each_cell_of_a_pipes_hand_off_is_as_its_table_says() {
    for route in [Route::CoreToReader, Route::ReaderToCore] {
        for (taken, row) in ON_A_PIPE {
            for (sent, expected) in SEEN.into_iter().zip(row) {
                let got = deliver(route, sent, taken, Ends::Open);
                assert_eq!(got, expected, "{route:?}, sent {sent:?}, taken {taken:?}");
            }
        }
    }
}

#[test]
fn a_hand_off_never_taken_is_by_how_its_receiver_ended() {
    let sent = [Seen::Run, Seen::Unrun];
    for route in Route::ALL {
        let piped = matches!(route, Route::CoreToReader | Route::ReaderToCore);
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
fn only_the_hook_and_the_audio_pass_hand_on_with_no_line() {
    for route in Route::ALL {
        let got = deliver(route, Seen::Unlined, Seen::Run, Ends::Open);
        let expected = if matches!(route, Route::HookToCore | Route::ToSpeech) {
            Delivery::Recorded
        } else {
            Delivery::Broken(Why::NotOnRoute)
        };
        assert_eq!(got, expected, "{route:?}");
    }
}

#[test]
fn every_other_cell_is_the_same_on_every_route() {
    for route in Route::ALL {
        for (taken, row) in ON_A_PIPE {
            for (sent, expected) in SEEN.into_iter().zip(row) {
                if sent == Seen::Unlined || taken == Seen::Unlined {
                    continue;
                }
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
