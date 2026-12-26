//! What the keyboard hook posted to speech, held against what it told Core of the
//! same key: a cut or a pause that never reached speech is replayed as one that
//! did not. The key's line says what became of the post, for whoever reads why;
//! nothing here judges by it.

use verbatim_input::{FromHook, KeySpeechEffect};
use verbatim_recording::line::{Kind, Line, Origin, Take};
use verbatim_speech::reducer::ToSpeech;

use crate::recording::{Process, Role};

/// Each key with an effect on speech that Core took and speech did not, in the
/// hook's order, which both keep.
///
/// The hook posts to speech before it posts to Core, and speech takes in the
/// order posted. So a key waits still, and is passed over, only where speech took
/// nothing that was posted after Core took the key, and its loop did not end. In
/// a log that lacks lines, so is one that may have come before its window.
pub(super) fn lost(process: &Process) -> Vec<String> {
    let threads = (
        process.thread_as(Role::Core),
        process.thread_as(Role::Speech),
    );
    let (Some(core), Some(speech)) = threads else {
        return Vec::new();
    };
    let of = |thread| {
        let places = process.threads.get(&thread).map(|thread| &thread.lines);
        let line = |place: &usize| Some((*place, process.lines.get(*place)?));
        places.into_iter().flatten().filter_map(line)
    };
    let mut posted = of(speech).filter_map(|(_, line)| posted(line)).peekable();
    // The latest line of another thread's that speech took, by its place; past
    // the log's last where its loop ended.
    let passed = of(speech).filter_map(|(_, line)| {
        if let Kind::Take(Take::Line(sent)) = &line.kind {
            let place = process.place(sent.get())?;
            let sender = process.lines.get(place)?.th;
            (sender != Origin::Thread(speech)).then_some(place)
        } else {
            matches!(line.kind, Kind::Over(_)).then_some(usize::MAX)
        }
    });
    let passed = passed.max();
    let window = process.window_start().unwrap_or_default();
    let window = process.lines.get(window).map(|line| (window, line.t));

    let mut found = Vec::new();
    for (place, line) in of(core) {
        let Kind::Take(Take::Key { item, .. }) = &line.kind else {
            continue;
        };
        let Ok(FromHook::Key(key)) = serde_json::from_str(item.text()) else {
            continue;
        };
        let Some(effect) = key.decision().speech else {
            continue;
        };
        let told = (key.key().get(), effect);
        // Speech took it, and what the hook posted before it.
        let earlier = |post: &(u64, KeySpeechEffect)| post.0 <= told.0;
        let mut reached = false;
        while let Some(post) = posted.next_if(earlier) {
            reached |= post == told;
        }
        let waits = passed.is_none_or(|passed| passed < place);
        let before = window.is_some_and(|(at, t)| at > 0 && (place < at || key.at_us() <= t));
        if !reached && !waits && !before {
            let (key, effect) = told;
            found.push(format!(
                "speech never took the {effect:?} of key {key}, which Core took at {}",
                line.t
            ));
        }
    }
    found
}

/// The hook's post that `line` takes, by its key's number and its effect.
fn posted(line: &Line) -> Option<(u64, KeySpeechEffect)> {
    let Kind::Take(Take::Key { seq, item, .. }) = &line.kind else {
        return None;
    };
    let item = serde_json::from_str(item.text()).ok()?;
    if matches!(item, ToSpeech::KeyPressed(key) if key.get() == *seq) {
        Some((*seq, KeySpeechEffect::Cancel))
    } else {
        matches!(item, ToSpeech::TogglePause).then_some((*seq, KeySpeechEffect::TogglePause))
    }
}

#[cfg(test)]
#[path = "cuts_tests.rs"]
mod tests;
