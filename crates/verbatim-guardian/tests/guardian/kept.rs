//! Whether a recorded run is kept as its scenario's recording
//! (`verbatim_scenario_replay::keep`): the test's run of Verbatim, which it
//! marks as the end-to-end runner does, is refused nothing, and refused for
//! each condition once the recording is altered to break it.

use std::collections::HashSet;
use std::io::Write as _;
use std::num::NonZeroU64;
use std::path::Path;
use std::sync::mpsc::channel;

use verbatim_control::protocol::{Frame, ReplyPayload, Request};
use verbatim_recording::finalize::NotWhole;
use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Cut, Gap, Json, Kind, Profile, Recorded, Sent, StopWhy, Stopped};
use verbatim_recording::load::{Ending, Folder, Log, Numbered};
use verbatim_recording::markers::{Did, MARKERS, Marker};
use verbatim_recording::start::Start;
use verbatim_recording::threads::SPEECH;
use verbatim_scenario::held::{self, Held, Level, Run, Said};
use verbatim_scenario::scenario::Scenario;
use verbatim_scenario::speech::{Expected, Steps};
use verbatim_scenario_replay::heard::{Unheard, held_to};
use verbatim_scenario_replay::keep::{Build, Candidate, Refusal, refusals};
use verbatim_scenario_replay::whole::{Checks, Of, check};
use verbatim_win32::clock::counter;
use verbatim_windows_calls::utf16::Utf16;

use super::recorded::recorded;
use super::{Names, bound, connected};

/// The token the test's markers say its run had.
const TOKEN: &str = "mwp1l";

/// The run the test makes: Verbatim starts, and nothing more is said.
const SCENARIO: &str = "\
reference none a test of the check
start body
fixture text-box text=\"a\"

body
start-reader
  until handled
press a
  until handled
";

/// Each frame of Verbatim's, once it is idle and its first utterance, the
/// recording's announcement, has ended: what it says until its control pipe
/// closes, as a live run hears it. The test runs on a desktop of its own, so
/// what Verbatim says of it after the announcement, and how long the wait for
/// idle takes, is the same on every machine.
fn heard(names: &Names) -> impl Iterator<Item = Frame> + use<> {
    let mut client = connected(&names.control);
    client.send(Request::SubscribeSpeech).expect("subscribed");
    let asked = client
        .send(Request::AwaitIdle {
            after_input: None,
            timeout_us: 5_000_000,
        })
        .expect("asked");
    let (send, frames) = channel();
    std::thread::spawn(move || {
        while let Ok(frame) = client.next_frame() {
            if send.send(frame).is_err() {
                return;
            }
        }
    });
    let (mut said, mut ended, mut idle) = (Vec::new(), false, false);
    while !idle || !ended {
        let frame = frames.recv_timeout(bound()).expect("the next frame");
        match &frame {
            Frame::SpeechEnded { .. } => ended = true,
            Frame::Reply { to, payload } if *to == asked => {
                assert!(matches!(payload, ReplyPayload::Idle), "{payload:?}");
                idle = true;
            }
            _ => {}
        }
        said.push(frame);
    }
    said.into_iter().chain(std::iter::from_fn(move || {
        frames.recv_timeout(bound()).ok()
    }))
}

/// What `frames` say was said, with when it was queued or played.
fn said(frames: Vec<Frame>) -> Vec<(u64, Said)> {
    let (mut said, mut utterances) = (Vec::new(), Vec::new());
    let mut started = HashSet::new();
    for frame in frames {
        match frame {
            Frame::SpeechQueued {
                utterance,
                text,
                queued_at,
                ..
            } => {
                utterances.push((utterance, said.len()));
                said.push((queued_at.0, Said::Utterance { text, ending: None }));
            }
            Frame::SpeechStarted { utterance, .. } => {
                started.insert(utterance);
            }
            Frame::SpeechEnded {
                utterance,
                ending: how,
            } => {
                let of = utterances.iter().find(|(each, _)| *each == utterance);
                if let Some((_, Said::Utterance { ending, .. })) = of.map(|(_, at)| &mut said[*at])
                {
                    *ending = Some(held::Ending::of(how, started.contains(&utterance)));
                }
            }
            Frame::Sound { indication, at, .. } => said.push((at.0, Said::Sound(indication))),
            _ => {}
        }
    }
    said
}

/// Marks in `folder` that the runner `did` that at `counter`, as the
/// end-to-end runner writes it.
fn mark(folder: &Path, counter: i64, did: Did) {
    let marker = Marker {
        counter,
        run: TOKEN.to_owned(),
        did,
    };
    let mut line = serde_json::to_string(&marker).expect("a marker");
    line.push('\n');
    let mut markers = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(folder.join(MARKERS))
        .expect("the markers");
    markers.write_all(line.as_bytes()).expect("the marker");
}

/// A recording made, the scenario it is of, and that scenario's snapshot,
/// which is what the run was heard to say as it ran.
struct Made {
    scenario: Scenario,
    snapshot: Steps<Expected>,
    candidate: Candidate,
}

impl Made {
    fn new(names: &Names) -> Self {
        let scenario = Scenario::parse("kept", SCENARIO).expect("a scenario");
        let [start, press] = <&[_; 2]>::try_from(&*scenario.steps).expect("two steps");
        let step = |step: &verbatim_scenario::scenario::Step| Did::Step {
            name: step.name(),
            act: step.words(),
        };
        let run = Run {
            token: TOKEN.to_owned(),
            level: Some(Level::Detailed),
        };
        let launched = counter();
        let folder = names.copies().join("recording");
        let mut frames = None;
        let sealed = recorded(names, None, |guardian| {
            guardian.core_started();
            guardian.expect_once("Core is ready");
            mark(&folder, launched, step(start));
            frames = Some(heard(names));
            mark(&folder, counter(), step(press));
            mark(&folder, counter(), Did::End);
        });
        let candidate = Candidate::load(&sealed).unwrap_or_else(|refused| {
            let account = std::fs::read_to_string(sealed.join("recorder.jsonl"));
            panic!("{refused}; its account: {account:?}")
        });
        let [launched, pressed, ended] = <&[_; 3]>::try_from(&*candidate.markers).expect("three");
        let said = said(frames.expect("the frames").collect());
        let mut held = Held::new(&scenario, None, run);
        for (step, from, to) in [(start, launched, pressed), (press, pressed, ended)] {
            let of_step = |(at, _): &&(u64, Said)| (from.t..to.t).contains(at);
            let here = said.iter().filter(of_step).map(|(_, said)| said.clone());
            held.step(step, &here.collect::<Vec<_>>())
                .expect("its speech");
        }
        let snapshot = held.said().clone();
        Self {
            scenario,
            snapshot,
            candidate,
        }
    }

    fn refused(&self, candidate: &Candidate) -> Vec<Refusal> {
        let snapshot = Some(self.snapshot.clone());
        refusals(candidate, &Build::this(), &self.scenario, snapshot)
    }

    /// What is refused of the recording as `alter` changes it.
    fn altered(&self, alter: impl FnOnce(&mut Candidate)) -> Vec<Refusal> {
        let mut altered = self.candidate.clone();
        alter(&mut altered);
        self.refused(&altered)
    }
}

/// Whether `id` is Core's log.
fn is_core(id: &LogId) -> bool {
    matches!(id, LogId::Core { .. })
}

/// Whether `id` is the listener's log.
fn is_listener(id: &LogId) -> bool {
    matches!(
        id,
        LogId::Reader {
            role: ReaderRole::Listener,
            ..
        }
    )
}

/// The log of `candidate` that `is` takes.
fn log(candidate: &mut Candidate, is: fn(&LogId) -> bool) -> &mut Log {
    let mut logs = candidate.folder.logs.iter_mut();
    logs.find(|log| is(&log.id)).expect("the log")
}

/// The first line of `log` whose kind `is` takes.
fn line(log: &mut Log, is: impl Fn(&Kind) -> bool) -> &mut Numbered {
    let mut lines = log.lines.iter_mut();
    lines
        .find(|line| is(&line.line.kind))
        .expect("a line of the kind")
}

/// A condition by name, and whether a refusal is of it.
type Condition = (&'static str, fn(&Refusal) -> bool);

/// The run as made is refused nothing, its recording saying what the run was
/// heard to say; and it is refused, by name, for each condition once it is
/// broken. Conditions whose breaks leave each other alone are broken in one
/// copy, since each copy is replayed.
#[test]
fn a_recorded_run_is_kept_only_when_whole_exact_and_as_its_snapshot_says() {
    on_own_desktop!();
    let names = Names::new("kept");
    let made = Made::new(&names);
    eprintln!("{:?}", made.snapshot);
    assert_eq!(made.refused(&made.candidate), []);

    let expect = |conditions: &[Condition], alter: &dyn Fn(&mut Candidate)| {
        let refused = made.altered(|candidate| alter(candidate));
        for (what, is) in conditions {
            let refusal = refused.iter().find(|refusal| is(refusal));
            let refusal = refusal.unwrap_or_else(|| panic!("{what}: not refused: {refused:?}"));
            let text = refusal.to_string();
            eprintln!("{what}: {}", text.lines().next().unwrap_or_default());
        }
    };
    expect(
        &[
            ("its account names a problem", |refusal| {
                matches!(refusal, Refusal::Account(_))
            }),
            ("another commit made a log", |refusal| {
                matches!(refusal, Refusal::OtherBuild(LogId::Reader { .. }, ..))
            }),
            ("another profile made a log", |refusal| {
                matches!(refusal, Refusal::OtherBuild(LogId::Core { .. }, ..))
            }),
            ("a log is not finalized", |refusal| {
                matches!(
                    refusal,
                    Refusal::NotWhole(NotWhole::Unfinalized(LogId::Reader { .. }))
                )
            }),
            ("a log was cut in finalizing", |refusal| {
                matches!(
                    refusal,
                    Refusal::NotWhole(NotWhole::Cut(LogId::Core { .. }, _))
                )
            }),
            ("a log could not be written further", |refusal| {
                matches!(refusal, Refusal::Stopped(..))
            }),
            ("a log lost lines", |refusal| {
                matches!(refusal, Refusal::Lost(_, _, 1))
            }),
        ],
        &|made| {
            made.problems.push("a log was left".to_owned());
            let listener = log(made, is_listener);
            listener.header.commit = "another".to_owned();
            listener.ending = Ending::Unfinalized;
            let core = log(made, is_core);
            core.header.profile = match Build::this().profile {
                Profile::Debug => Profile::Release,
                Profile::Release => Profile::Debug,
            };
            line(core, is_pass).line.kind = Kind::Cut(Cut {
                why: "its rest was not saved".to_owned(),
            });
            line(core, is_pass).line.kind = Kind::Gap(Gap {
                lost: NonZeroU64::MIN,
            });
            line(core, is_stopped).line.kind = Kind::Stopped(Stopped {
                why: StopWhy::Failed("the disk is full".to_owned()),
            });
        },
    );
    expect(
        &[
            ("the guardian has no log", |refusal| {
                matches!(
                    refusal,
                    Refusal::NotWhole(NotWhole::Missing(LogId::Guardian))
                )
            }),
            (
                "the listener has no log",
                |refusal| matches!(refusal, Refusal::NotWhole(NotWhole::Missing(id)) if is_listener(id)),
            ),
        ],
        &|made| {
            let logs = &mut made.folder.logs;
            logs.retain(|log| log.id != LogId::Guardian && !is_listener(&log.id));
        },
    );
    expect(
        &[(
            "Core has no log",
            |refusal| matches!(refusal, Refusal::NotWhole(NotWhole::Missing(id)) if is_core(id)),
        )],
        &|made| made.folder.logs.retain(|log| !is_core(&log.id)),
    );
    expect(
        &[("Core read the clock once more", |refusal| {
            matches!(refusal, Refusal::Differs(1, _))
        })],
        &|made| {
            let lines = &mut log(made, is_core).lines;
            lines.remove(clock_read(lines));
        },
    );
    expect(
        &[("Core read the clock once less", |refusal| {
            matches!(refusal, Refusal::Differs(1, _))
        })],
        &|made| {
            let lines = &mut log(made, is_core).lines;
            let at = clock_read(lines);
            let mut twice = lines[at].clone();
            let after = lines.last().expect("a last line").n;
            twice.n = after.checked_add(1).expect("a number after it");
            lines.insert(at + 1, twice);
        },
    );
    expect(
        &[("Core's loop has no end, though it quit", |refusal| {
            matches!(refusal, Refusal::Unended(LogId::Core { .. }))
        })],
        &|made| {
            // Its thread stops in its last turn, whose end nothing else says.
            let lines = &mut log(made, is_core).lines;
            let quits = lines.iter().find(|line| is_stopped(&line.line.kind));
            let core = quits.expect("its stopped line").line.th;
            let over = |line: &Numbered| matches!(line.line.kind, Kind::Over(_));
            let over = lines
                .iter()
                .position(|line| line.line.th == core && over(line));
            let over = over.expect("its loop's end");
            let mut place = 0;
            lines.retain(|line| {
                place += 1;
                place <= over || line.line.th != core || is_stopped(&line.line.kind)
            });
        },
    );
    expect(
        &[("speech's loop has no end, though Core quit", |refusal| {
            matches!(refusal, Refusal::SpeechUnended(LogId::Core { .. }))
        })],
        &|made| {
            let lines = &mut log(made, is_core).lines;
            let speaks = |kind: &Kind| matches!(kind, Kind::Thread(start) if start.name.as_deref() == Some(SPEECH));
            let speech = lines.iter().find(|line| speaks(&line.line.kind));
            let speech = speech.expect("speech's thread").line.th;
            let whole = lines.len();
            lines.retain(|line| line.line.th != speech || !matches!(line.line.kind, Kind::Over(_)));
            assert_eq!(lines.len() + 1, whole, "speech's loop ended once");
        },
    );
    expect(
        &[("Core played another event's sound", |refusal| {
            matches!(refusal, Refusal::Differs(1, _))
        })],
        &|made| departs(&mut made.folder),
    );
    departures_fail_by_who_made_them(&made.candidate.folder);
    let unheard = refusals(&made.candidate, &Build::this(), &made.scenario, None);
    assert_eq!(unheard, [Refusal::Speech(Unheard::NoSnapshot)]);
    speech_cases(&made);
}

/// Has Core's log say that it played another event's sound, and what the
/// replay does then a departure and nothing else.
fn departs(folder: &mut Folder) {
    let sound = |kind: &Kind| {
        matches!(kind, Kind::Send(Sent::Hand { item, .. })
            if item.text().contains("\"earcon\":\"Start\""))
    };
    let core = folder.logs.iter_mut().find(|log| is_core(&log.id));
    let line = line(core.expect("Core's log"), sound);
    if let Kind::Send(Sent::Hand { item, .. }) = &mut line.line.kind {
        let other = item.text().replace("Start", "Exit");
        let other: serde_json::Value = serde_json::from_str(&other).expect("JSON");
        *item = Json::of(&other).expect("JSON");
    }
}

/// A departure fails a recording opened by its path when this build made it,
/// and is listed when another did, unless it is a scenario's.
fn departures_fail_by_who_made_them(whole: &Folder) {
    let mut own = whole.clone();
    departs(&mut own);
    let mut others = own.clone();
    for log in &mut others.logs {
        "another".clone_into(&mut log.header.commit);
    }
    let outcome = |folder: &Folder, of| {
        let checked = check(folder.clone(), of, Checks::Restores).expect("one Core");
        let [checked] = <[_; 1]>::try_from(checked).expect("one Core");
        checked.outcome.map(|listed| listed.departures.len())
    };
    for (folder, of) in [
        (&own, Of::Opened),
        (&own, Of::Scenario),
        (&others, Of::Scenario),
    ] {
        let why = outcome(folder, of).expect_err("it departs");
        assert!(why.contains("CoreSound"), "{of:?}: {why}");
    }
    assert_eq!(outcome(&others, Of::Opened), Ok(1));
}

/// Whether `kind` is one of the audio thread's passes.
fn is_pass(kind: &Kind) -> bool {
    matches!(kind, Kind::Pass(_))
}

/// Whether `kind` is why a log's recording stopped.
fn is_stopped(kind: &Kind) -> bool {
    matches!(kind, Kind::Stopped(_))
}

/// The place in `lines` of the first clock read.
fn clock_read(lines: &[Numbered]) -> usize {
    let read = |line: &Numbered| matches!(line.line.kind, Kind::Clock(_));
    lines.iter().position(read).expect("a clock read")
}

/// What a recording's speech is refused for, which needs no replay.
fn speech_cases(made: &Made) {
    let expect = |what: &str, is: fn(&Unheard) -> bool, alter: &dyn Fn(&mut Candidate)| {
        let mut altered = made.candidate.clone();
        alter(&mut altered);
        let Candidate {
            folder, markers, ..
        } = &altered;
        let snapshot = Some(made.snapshot.clone());
        let why = held_to(folder, markers, &made.scenario, snapshot).expect_err(what);
        eprintln!("{what}: {why}");
        assert!(is(&why), "{what}: {why:?}");
    };
    expect(
        "nothing is marked",
        |why| *why == Unheard::Unmarked,
        &|made| made.markers.clear(),
    );
    expect(
        "two runs marked it",
        |why| matches!(why, Unheard::TwoRuns(..)),
        &|made| "zzz2z".clone_into(&mut made.markers[1].marker.run),
    );
    expect(
        "the steps' end is not marked",
        |why| matches!(why, Unheard::OtherSteps(..)),
        &|made| drop(made.markers.pop()),
    );
    expect(
        "a step's speech is before its marker",
        |why| matches!(why, Unheard::Step { .. }),
        &|made| made.markers[0].t = made.markers[1].t,
    );
    expect(
        "Core did not record at a level with a known announcement",
        |why| matches!(why, Unheard::NoLevel(LogId::Core { .. }, Some(_))),
        &|made| {
            for line in &mut log(made, is_core).lines {
                if let Kind::Process(process) = &mut line.line.kind
                    && let Start::Core(core) = &mut process.start
                {
                    for argument in &mut core.arguments {
                        if argument.lossy() == "detailed" {
                            *argument = Utf16::from("recorder-failed");
                        }
                    }
                }
            }
        },
    );
    let speech = |made: &mut Candidate, what: &str, change: fn(&mut Recorded)| {
        let core = log(made, is_core);
        let is = |kind: &Kind| matches!(kind, Kind::Speech(speech) if speech.what == what);
        if let Kind::Speech(speech) = &mut line(core, is).line.kind {
            change(speech);
        }
    };
    expect(
        "a line of speech does not read back",
        |why| matches!(why, Unheard::Unread { .. }),
        &|made| {
            let says = |kind: &Kind| matches!(kind, Kind::Send(Sent::Hand { item, .. }) if item.text().starts_with("{\"Say\":"));
            if let Kind::Send(Sent::Hand { item, .. }) =
                &mut line(log(made, is_core), says).line.kind
            {
                *item = Json::of(&serde_json::json!({"Say": "none"})).expect("JSON");
            }
        },
    );
    expect(
        "a sound was not played",
        |why| matches!(why, Unheard::Step { .. }),
        &|made| {
            speech(made, "sound", |speech| {
                "unplayed".clone_into(&mut speech.what);
            });
        },
    );
}
