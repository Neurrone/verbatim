//! What Core's inbox gives it after its last step is taken, each with its line, and
//! dropped: a key pressed as Verbatim quits among them, so that the replay tells it
//! from one Core lost.

use verbatim_core_rewrite::{Exit, Leaving};
use verbatim_input::FromHook;
use verbatim_live::core_shell::door::link::Arrived;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Take};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::carrier::HookStamp;
use verbatim_recording::recorder::testing::{TestLines as _, by};
use verbatim_windows_calls::api::route::Route;

use super::tests::detached_into;
use super::{Devices as _, Item, ToCore};

/// What the hook posts Core of Enter, pressed as Core quits, and of its release.
fn enter() -> [FromHook; 2] {
    let press = r#"{"key":{"key":7,"at_us":1,"event":{"vk":13,"scan_code":0,"extended":false,"injected":true,"pressed":true},"decision":{"speech":"cancel","act":{"reaches":{"place":null,"observed":null,"typing":"translated_or_passed","toggle":null}},"modifier":false}}}"#;
    let press = serde_json::from_str(press).expect("a key's press");
    [press, FromHook::Handled(1)]
}

/// Has Core leave, as `leaving` says, with Enter, its release, a pipe's end and an
/// item waiting in its inbox, in that order; and gives the `take` lines it wrote.
fn takes_of(leaving: Leaving) -> Vec<Take> {
    let one = std::num::NonZeroU32::MIN;
    let core = LogId::Core {
        pid: one,
        generation: one,
    };
    let memory = Memory::start(core).expect("a memory recorder");
    let mut shell = detached_into(memory.recorder);
    let inbox = shell.inbox.outside();
    for (place, told) in (1..).zip(enter()) {
        inbox.post(ToCore::Hooked(HookStamp.stamp(7, place, told)));
    }
    let generation =
        verbatim_protocol::peer::PeerGeneration(verbatim_protocol::peer::fixtures::request(3));
    let ended = memory
        .recorder
        .send(Route::CoreInbox, Item::Ended(generation));
    inbox.post(ToCore::Arrived(Arrived::Ended(ended)));
    inbox.send(Item::Hooked);
    let after = crate::tests::after_turns(memory.recorder);
    let trace = verbatim_protocol::peer::fixtures::TRACE;
    let bound = crate::tests::instant() + std::time::Duration::from_secs(2);
    shell.wind_down(Exit::asked(leaving, trace), bound, &after);
    let lines = memory.log().expect("the log loads").lines;
    let takes = lines.into_iter().filter_map(|line| match line.line.kind {
        Kind::Take(take) => Some(take),
        _ => None,
    });
    takes.collect()
}

/// Holds that Enter and its release, behind the word on which Core leaves as `leaving`
/// says, are taken as every other item is, in the order they were posted.
fn takes_all(leaving: Leaving) {
    let takes = takes_of(leaving);
    let [press, release, Take::Line(_), Take::Line(_)] = takes.as_slice() else {
        panic!("{takes:#?}");
    };
    for ((place, told), take) in (1..).zip(enter()).zip([press, release]) {
        let Take::Key {
            seq: 7,
            place: at,
            item,
        } = take
        else {
            panic!("{take:?}");
        };
        let told = serde_json::to_string(&told).expect("the hook's word");
        assert_eq!((*at, item.text()), (place, told.as_str()));
    }
}

/// What is asked of a synthesizer's host, and what comes of it, is carried out
/// though no reader's exit is awaited, since the exit's words may wait for that
/// host: they are heard to their end by eSpeak NG's own, launched only once Core
/// leaves. The exit then ends speech, and ends as the words do, not at its bound.
#[test]
fn a_host_is_served_until_the_exits_words_end() {
    let (mut shell, menu_loop, memory) = super::control_tests::recorded();
    drop(menu_loop);
    // Its theme has no sound file, so the exit's words are said.
    shell.facts.renderer = verbatim_speech::Renderer::builtin();
    let one = verbatim_protocol::peer::fixtures::request(1);
    let asked = crate::speech::tests::asking(one, &["espeak"]);
    shell.devices.speak(asked, &by());
    assert!(!shell.table.awaiting(), "no reader's exit is awaited");
    let after = crate::tests::after_turns(memory.recorder);
    let trace = verbatim_protocol::peer::fixtures::TRACE;
    let bound = crate::tests::instant() + std::time::Duration::from_secs(20);
    shell.wind_down(Exit::asked(Leaving::Quit, trace), bound, &after);
    assert!(crate::tests::instant() < bound, "it ends at the words' end");
    let lines = crate::speech::tests::lines(&memory);
    let hosts = lines.iter().filter(|(what, _)| what == "host_started");
    assert_eq!(hosts.count(), 1, "{lines:?}");
    let (what, last) = lines.last().expect("the end's line");
    assert_eq!(what, "end", "{lines:?}");
    assert_eq!(last["ending"], "Completed", "{lines:?}");
    let written = memory.written().expect("the lines");
    let over: Vec<_> = written.iter().filter(|(kind, _)| *kind == "over").collect();
    assert_eq!(
        over.len(),
        2,
        "Core's turns and speech's are over: {over:?}"
    );
}

/// A key pressed as Core quits.
#[test]
fn a_key_behind_the_quit_is_taken() {
    takes_all(Leaving::Quit);
}

/// A key pressed as another Verbatim replaces this one.
#[test]
fn a_key_behind_the_replacing_is_taken() {
    takes_all(Leaving::Replaced);
}
