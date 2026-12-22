//! What the loader refuses in a log's text and in a recording's folder.

use crate::recorder::route::Route;
use std::num::{NonZeroU32, NonZeroU64};

use super::{
    Recorded, clock_line, core_id, empty, finalizer, header, line, load, log_text, log_text_with,
    opened_with, opening, outpost_id, process_start, recorder, refused, thread_line,
};
use crate::ids::{LogId, ReaderRole};
use crate::line::{
    Answer, Call, Clock, Cut, End, Exit, Gap, GenerationLine, Header, Kind, Release, Sent, StopWhy,
    Stopped, Take, VERSION,
};
use crate::load::{Ending, LoadError, load_folder, load_log};
use crate::raw::Raw;
use crate::recorder::testing::TestLines as _;
use crate::recorder::{Carrier, GuardianLines as _};

#[test]
fn a_take_of_a_stamp_no_line_holds_is_refused() {
    let core = core_id(12);
    let Recorded {
        recorder, bytes, ..
    } = recorder(core, Vec::new(), 0);
    recorder.take(recorder.send(Route::CoreInbox, 1_u8));
    // Broken on purpose: the send line is removed, so the take names
    // nothing.
    let text = String::from_utf8(bytes.lock().unwrap().clone()).unwrap();
    let broken: String = text
        .lines()
        .filter(|line| !line.contains("\"sd\":"))
        .flat_map(|line| [line, "\n"])
        .collect();
    let error = load_log(core, &[(NonZeroU32::MIN, broken.as_bytes())], &empty()).unwrap_err();
    assert!(
        matches!(&error, LoadError::Rule { why, .. } if why.contains("no send or receive line")),
        "{error}"
    );
    // The unbroken log loads.
    load(core, &bytes).unwrap();
}

#[test]
fn an_answer_to_no_call_and_an_object_never_given_are_refused() {
    let core = core_id(15);
    let answered = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Answer(Answer {
                call: NonZeroU64::new(2).unwrap(),
                result: Raw::Null,
            }),
        )],
    );
    assert!(refused(core, &answered).contains("no call"));

    let called = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Call(Call {
                kind: "Get".to_owned(),
                args: vec![Raw::Object("o1.1".parse().unwrap())],
            }),
        )],
    );
    assert!(refused(core, &called).contains("no answer or callback gave"));

    let released = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Release(Release {
                reference: "r1.1".parse().unwrap(),
                object: "o1.1".parse().unwrap(),
            }),
        )],
    );
    assert!(refused(core, &released).contains("a release of o1.1"));
}

#[test]
fn the_loader_refuses_threads_out_of_their_order() {
    let core = core_id(50);
    let skipped = opened_with(core, vec![thread_line(core, 3)]);
    assert!(refused(core, &skipped).contains("thread 3 is numbered where thread 2 is next"));

    let twice = opened_with(core, vec![thread_line(core, 2), thread_line(core, 2)]);
    assert!(refused(core, &twice).contains("numbered twice"));

    let unnumbered = opened_with(core, vec![clock_line(core, 2)]);
    assert!(refused(core, &unnumbered).contains("before its thread line"));

    // A stopped line may come from the thread numbered next, whose own
    // line the failure kept from being written, and from no other.
    let stop = |th| line(core, th, 2, Kind::Stopped(Stopped { why: StopWhy::Quit }));
    let next = opened_with(core, vec![thread_line(core, 2), stop(3)]);
    load_log(
        core,
        &[(NonZeroU32::MIN, log_text(&next).as_bytes())],
        &empty(),
    )
    .unwrap();
    let beyond = opened_with(core, vec![thread_line(core, 2), stop(4)]);
    assert!(refused(core, &beyond).contains("thread 4 writes a stopped line"));
}

/// A channel keeps its order, so a hand-off taken behind an earlier one of its
/// thread's on its route that waits still is a log with a `take` missing;
/// another route's, or one whose `take` lost lines may have held, is not.
#[test]
fn the_loader_refuses_a_hand_off_passed_over() {
    let core = core_id(50);
    let hand = |route| {
        let item = crate::line::Json::of(&1).unwrap();
        line(core, 1, 1, Kind::Send(Sent::Hand { route, item }))
    };
    let take = |n| {
        line(
            core,
            1,
            1,
            Kind::Take(Take::Line(NonZeroU64::new(n).unwrap())),
        )
    };
    let of = |lines| {
        load_log(
            core,
            &[(
                NonZeroU32::MIN,
                log_text(&opened_with(core, lines)).as_bytes(),
            )],
            &empty(),
        )
    };
    let (inbox, speech) = (Route::CoreInbox, Route::ToSpeech);
    let passed = opened_with(core, vec![hand(inbox), hand(inbox), take(4)]);
    assert!(refused(core, &passed).contains("though line 3, handed on before it, was not taken"));
    of(vec![hand(inbox), hand(inbox), take(3), take(4)]).unwrap();
    of(vec![hand(speech), hand(inbox), take(4)]).unwrap();
    let gap = line(
        core,
        1,
        1,
        Kind::Gap(Gap {
            lost: NonZeroU64::MIN,
        }),
    );
    of(vec![hand(inbox), hand(inbox), gap, take(4)]).unwrap();
}

/// The run's clock never goes back on a thread, so a log where it does is
/// damaged; two threads' readings may be written out of their order.
#[test]
fn the_loader_refuses_a_clock_that_goes_back_on_a_thread() {
    let core = core_id(50);
    let clock = |th, us| line(core, th, 1, Kind::Clock(Clock { us }));
    let back = opened_with(core, vec![clock(1, 7), clock(1, 5)]);
    assert!(refused(core, &back).contains("the clock goes back on its thread, from 7 to 5"));
    let apart = opened_with(core, vec![thread_line(core, 2), clock(2, 7), clock(1, 5)]);
    load_log(
        core,
        &[(NonZeroU32::MIN, log_text(&apart).as_bytes())],
        &empty(),
    )
    .unwrap();
}

#[test]
fn the_loader_refuses_lines_out_of_their_place() {
    let core = core_id(51);
    let other = outpost_id(52);
    let mut foreign = opening(core);
    foreign.push(clock_line(other, 1));
    assert!(refused(core, &foreign).contains("a line of outpost-52-1"));

    let second = opened_with(core, vec![line(core, 1, 1, Kind::Process(process_start()))]);
    assert!(refused(core, &second).contains("a second process line"));

    let headless = vec![thread_line(core, 1)];
    assert!(refused(core, &headless).contains("does not begin with its process line"));

    let not_first = vec![line(core, 2, 0, Kind::Process(process_start()))];
    assert!(refused(core, &not_first).contains("not its first thread's"));

    let after_end = opened_with(
        core,
        vec![
            finalizer(
                core,
                Kind::End(End {
                    exit: Exit::Code(0),
                }),
            ),
            clock_line(core, 1),
        ],
    );
    assert!(refused(core, &after_end).contains("after the log's end"));

    let after_stop = opened_with(
        core,
        vec![
            line(core, 1, 1, Kind::Stopped(Stopped { why: StopWhy::Quit })),
            clock_line(core, 1),
        ],
    );
    assert!(refused(core, &after_stop).contains("after recording stopped"));

    let finalizer_clock = opened_with(core, vec![finalizer(core, Kind::Clock(Clock { us: 1 }))]);
    assert!(refused(core, &finalizer_clock).contains("the finalizing wrote a clock line"));

    let thread_cut = opened_with(
        core,
        vec![line(core, 1, 1, Kind::Cut(Cut::Torn(NonZeroU64::MIN)))],
    );
    assert!(refused(core, &thread_cut).contains("a thread wrote a cut line"));

    let overflow = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Gap(Gap {
                lost: NonZeroU64::MAX,
            }),
        )],
    );
    assert!(refused(core, &overflow).contains("past the last number"));

    let generation = opened_with(
        core,
        vec![line(
            core,
            1,
            1,
            Kind::Generation(GenerationLine::End {
                n: NonZeroU32::MIN,
                why: "quit".to_owned(),
            }),
        )],
    );
    assert_eq!(
        refused(core, &generation),
        "a generation line, which only the guardian writes"
    );
}

#[test]
fn the_loader_refuses_segments_out_of_their_order_and_other_versions() {
    let core = core_id(53);
    let text = log_text(&opening(core));
    let third = NonZeroU32::new(3).unwrap();
    let error = load_log(
        core,
        &[(NonZeroU32::MIN, text.as_bytes()), (third, b"")],
        &empty(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "core-53-1's segments are not numbered from 1 in turn"
    );

    let later = Header {
        version: VERSION + 1,
        ..header()
    };
    let text = log_text_with(&later, &opening(core));
    assert!(matches!(
        load_log(core, &[(NonZeroU32::MIN, text.as_bytes())], &empty()),
        Err(LoadError::Header { why })
            if why.contains(&format!("its version is {}", VERSION + 1))
    ));
}

#[test]
fn a_torn_last_line_is_the_cut_and_a_torn_line_elsewhere_is_refused() {
    let core = core_id(16);
    let whole = log_text(&opening(core));
    let mut last = whole.clone().into_bytes();
    last.extend_from_slice(b"{\"p\":\"core-16-1\",\"h\":1");
    last.extend_from_slice(&[0; 64]);
    let log = load_log(core, &[(NonZeroU32::MIN, &last)], &empty()).unwrap();
    assert_eq!(
        log.ending,
        Ending::Unfinalized {
            torn: NonZeroU64::new(22)
        }
    );
    assert_eq!(log.lines.len(), 2);

    // A next segment prepared ahead and never written does not make the
    // torn line an inner one.
    let second = NonZeroU32::new(2).unwrap();
    let third = NonZeroU32::new(3).unwrap();
    let log = load_log(
        core,
        &[(NonZeroU32::MIN, &last), (second, &[0; 32]), (third, b"")],
        &empty(),
    )
    .unwrap();
    assert_eq!(
        log.ending,
        Ending::Unfinalized {
            torn: NonZeroU64::new(22)
        }
    );

    // A torn line before a segment that holds lines is refused.
    let next = clock_line(core, 1).text().unwrap();
    let error = load_log(
        core,
        &[(NonZeroU32::MIN, &last), (second, next.as_bytes())],
        &empty(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "core-16-1's segment 1 holds a torn line before its log's last"
    );

    // An empty segment before one that holds lines is refused.
    let error = load_log(
        core,
        &[
            (NonZeroU32::MIN, whole.as_bytes()),
            (second, &[0; 8]),
            (third, next.as_bytes()),
        ],
        &empty(),
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "core-16-1's segment 2 holds nothing, before a segment that holds lines"
    );

    // A byte after the zeros is found however far on it is: in the first
    // block compared, at a block's end, and in a last block cut short.
    for zeros in [2, 4095, 10_000] {
        let mut stray = whole.clone().into_bytes();
        stray.resize(stray.len() + zeros, 0);
        load_log(core, &[(NonZeroU32::MIN, &stray)], &empty()).expect("zeros alone");
        stray.push(b'x');
        let error = load_log(core, &[(NonZeroU32::MIN, &stray)], &empty()).unwrap_err();
        assert!(matches!(error, LoadError::Torn { .. }), "{zeros}: {error}");
    }
}

#[test]
fn a_folder_entry_that_is_no_part_of_a_recording_is_refused() {
    let folder = verbatim_test_temp::TempFolder::new("recording-stray");
    std::fs::write(folder.path().join("speech-core-1-1.wav"), b"").unwrap();
    std::fs::write(folder.path().join("video.jsonl"), b"").unwrap();
    assert_eq!(load_folder(folder.path()).unwrap().logs, []);
    for stray in [
        "notes.txt",
        "speech-outpost-1-1.wav",
        "modules",
        "core-1-1-+1.jsonl",
    ] {
        std::fs::write(folder.path().join(stray), b"").unwrap();
        assert_eq!(
            load_folder(folder.path()).unwrap_err().to_string(),
            format!(
                "{} is no part of a recording",
                folder.path().join(stray).display()
            )
        );
        std::fs::remove_file(folder.path().join(stray)).unwrap();
    }
}

/// Only the guardian's log holds `exit` lines: Core's shell reads its
/// readers' codes through its recorded process calls.
#[test]
fn an_exit_line_loads_only_in_the_guardians_log() {
    let one = NonZeroU32::MIN;
    let exit = || crate::line::ExitLine {
        pid: one,
        created: crate::line::Got::Read(1),
        code: crate::line::Got::Read(0),
    };
    let guardian = crate::memory::Memory::start(LogId::Guardian).unwrap();
    Carrier::of(guardian.recorder).exit(exit);
    assert!(guardian.log().is_ok());
    let core = crate::memory::Memory::start(LogId::Core {
        pid: one,
        generation: one,
    })
    .unwrap();
    Carrier::of(core.recorder).exit(exit);
    assert!(core.log().is_err());
    let reader = crate::memory::Memory::start(LogId::Reader {
        role: ReaderRole::Outpost,
        pid: one,
        generation: one,
        peer: NonZeroU64::MIN,
    })
    .unwrap();
    Carrier::of(reader.recorder).exit(exit);
    assert!(reader.log().is_err());
}

/// A folder holds segments, its extra files, Core's sound files among
/// them, and its named files; a reader's or the guardian's sound file, or
/// any other name, is no entry.
#[test]
fn a_folders_entries_are_segments_extra_and_named_files() {
    use crate::extra::Extra;
    use crate::load::{Entry, Named};
    assert!(matches!(
        Entry::parse("core-7-2-3.jsonl"),
        Some(Entry::Segment(_))
    ));
    assert!(matches!(
        Entry::parse("speech-core-7-2.wav"),
        Some(Entry::Extra(Extra::Sound(LogId::Core { .. })))
    ));
    assert_eq!(
        Entry::parse("video-join.log"),
        Some(Entry::Extra(Extra::JoinLog))
    );
    assert_eq!(
        Entry::parse("video.jsonl"),
        Some(Entry::Named(Named::Video))
    );
    assert_eq!(Entry::parse("speech-guardian.wav"), None);
    assert_eq!(Entry::parse("notes.txt"), None);
}
