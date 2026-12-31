//! What a world's threads hand on and write to their pipes, each held
//! against its recorded `send`.

use std::num::{NonZeroU32, NonZeroU64};
use std::rc::Rc;

use verbatim_recording::ids::{Dir, PipeId, PipePlace};
use verbatim_recording::line::Recorded;
use verbatim_windows_calls::api::route::Route;

use super::World;
use crate::judge::{Lack, Note, same, same_but_for_added, same_settings, told_by_file};
use crate::tables::{self, Other};

/// Where a hand-off to speech holds the number of the utterance it says.
pub const SPOKEN: &str = "/Say/sequence/utterance";

impl World {
    /// Matches the hand-off `content`, its JSON text, on `route`, made now, to its
    /// thread's next line, and says that line's number: a hand-off on the same
    /// route, whose other content is a departure, but for a table of keys'
    /// ([`tables::compared`]). A save's is compared as the settings it holds
    /// ([`same_settings`]), and what the settings dialog is told and speech is asked
    /// but for the settings this build adds ([`same_but_for_added`]).
    pub fn match_send(&mut self, route: Route, content: &str) -> Option<NonZeroU64> {
        let lack = || Lack::HandOff(serde_json::from_str(content).unwrap_or_default());
        let process = Rc::clone(&self.process);
        let by_file = |in_use| {
            let started = crate::core::started(&process).ok()?;
            told_by_file(started.begins.settings(), in_use)
        };
        let same = |recorded: &str| {
            if route == Route::CoreToSaver {
                same_settings(content, recorded)
            } else if [Route::CoreToGui, Route::ToSpeech].contains(&route) {
                same_but_for_added(content, recorded, by_file)
            } else {
                same(content, recorded)
            }
        };
        let other = |recorded: &str| (!same(recorded)).then(|| recorded.to_owned());
        let (number, other) = self.asks(|cursor| cursor.hand(route, lack, other))?;
        if let Some(recorded) = other {
            // Core's commands, or how it makes the configuration, may be others
            // than when it was recorded; a table one side did not give the hook is
            // a miss.
            if route == Route::CoreToHook {
                match tables::compared(content, &recorded) {
                    Other::Table(differs) => {
                        let mut judge = self.judge.borrow_mut();
                        judge.notes.push(Note::Table(self.process.id, differs));
                        return Some(number);
                    }
                    Other::Unlike => {
                        self.wrong(format_args!(
                            "the hook was given {content}, recorded {recorded}"
                        ));
                        return Some(number);
                    }
                    Other::NoTable => {}
                }
            }
            self.differs(format_args!(
                "a hand-off on {route:?} differs from its recorded one: replayed {content}, \
                 recorded {recorded}"
            ));
        }
        Some(number)
    }

    /// Holds the utterance `id`, said now, whose hand-off writes `content`,
    /// against its thread's next line, and says that line's number, if it is an utterance's.
    /// Its words are compared with the recording's at the end.
    pub fn says(&mut self, id: u64, content: &serde_json::Value) -> Option<NonZeroU64> {
        let lack = || Lack::Said(content.clone());
        let read = |text: &str| serde_json::from_str(text).unwrap_or(serde_json::Value::Null);
        let (number, recorded) = self.asks(|cursor| cursor.hand(Route::ToSpeech, lack, read))?;
        let said = recorded.pointer(SPOKEN);
        if said.and_then(serde_json::Value::as_u64) != Some(id) {
            self.differs(format_args!(
                "Core said {content}, where its hand-off to speech was {recorded}"
            ));
        }
        Some(number)
    }

    /// Holds the `speech` line `made`, made now, against its thread's next line.
    pub fn observed(&mut self, made: &Recorded) {
        let item = made.item.text();
        let other = |recorded: &str| (!same(item, recorded)).then(|| recorded.to_owned());
        let other = self.asks(|cursor| cursor.speech(made, other));
        if let Some(recorded) = other.flatten() {
            let what = &made.what;
            self.differs(format_args!(
                "speech's line {what:?} differs: replayed {item}, recorded {recorded}"
            ));
        }
    }

    /// Holds the message of Core's at `at`, made now, against its thread's next
    /// line.
    pub fn sends(&mut self, at: PipePlace) {
        let _ = self.asks(|cursor| cursor.message(at));
    }

    /// The place on its pipe, as the replayed shell counted it, of each
    /// message to Core the replay made since this was last asked, in order;
    /// none for one that its thread's next line was not, which no live reader
    /// wrote.
    pub fn wrote(&mut self) -> Vec<Option<NonZeroU32>> {
        std::mem::take(&mut self.wrote)
    }

    /// The content of the hand-off the `send` line at `place` gave, its JSON
    /// text; none for another line.
    pub(crate) fn sent(&self, place: usize) -> Option<&str> {
        crate::recording::hand_of(&self.process.lines.get(place)?.kind)
    }

    /// Lists the hand-off, or the message, whose `send` is at `place`, which its
    /// receiver takes now and was not given by the replay: its replayed thread did
    /// not make it, or made it and it was lost on the way. The receiver goes on with
    /// the recorded one. None is listed of a turn the replay does not run, nor one
    /// not made by a thread whose replay was over before it, at a miss it follows
    /// from.
    pub fn not_given(&mut self, place: usize) {
        if !self.runs_line(place) {
            return;
        }
        let thread = self.process.thread_of(place);
        if let Some(cursor) = thread.and_then(|thread| self.cursor(thread)) {
            cursor.not_given(place);
        }
    }

    /// How a write to Core made now at the place `at`, as the replayed shell
    /// counted it, ended: its error, where the live one failed as it was made.
    pub fn unwritten(&mut self, at: NonZeroU32) -> Option<std::io::Error> {
        let pipe = PipeId {
            child: self.process.id,
            dir: Dir::ToCore,
        };
        let message = PipePlace { pipe, place: at };
        if self.asks(|cursor| cursor.message(message)).is_none() {
            self.wrote.push(None);
            return None;
        }
        let failed = self.asks(|cursor| Some(cursor.unwritten())).flatten();
        if failed.is_none() {
            self.wrote.push(Some(at));
        }
        failed
    }
}
