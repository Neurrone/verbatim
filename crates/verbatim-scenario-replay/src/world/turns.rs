//! One process's world as the source of its typed calls' answers, with the
//! callbacks delivered inside the calls it answers.

use std::cell::RefCell;
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::Arc;

use verbatim_recording::blob::Hash;
use verbatim_recording::line::{Json, Kind};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{
    Call as Typed, Callback, ReplayedSink, Source, Unanswered, WinEventSink,
};
use verbatim_windows_calls::object::ObjectId;

use super::World;

/// A process's world as the source of its typed calls' answers, which
/// every platform of the process shares.
#[derive(Clone, Debug)]
pub struct Turns(pub Rc<RefCell<World>>);

impl Turns {
    /// Delivers the callbacks delivered inside the call answered last, and then
    /// judges that call where its recorded one never returned, as
    /// Windows ran them on its thread before it returned: each in its
    /// order, its turn's place moved to its `delivered` line and, once it
    /// ran, past its lines, so that the call's thread goes on at the call's
    /// answer, each with the event number its line holds. A callback
    /// whose lines hold a `panic` line is dropped undelivered, as the live
    /// one was. What each heard waits in its sink's builder for its
    /// thread's turn to hand it over.
    ///
    /// Each delivery runs under the replay's catch: a panic in it, whose
    /// lines hold none, is listed as a miss before it unwinds on, so that
    /// the catch of a job or a registration item around the call, which
    /// the recording holds panicking, cannot take it for its own
    /// (Claude, 2026-12-20).
    fn called_back(&self) {
        let (inside, unreturned) = {
            let mut world = self.0.borrow_mut();
            (std::mem::take(&mut world.inside), world.unreturned.take())
        };
        for delivered in inside {
            let (sink, outer) = {
                let mut world = self.0.borrow_mut();
                let outer = world.calling;
                (world.entered_callback(delivered), outer)
            };
            let ran = crate::caught::catching(|| match sink {
                Some(Inside::Uia(sink, callback, number)) => sink.deliver(callback, number),
                Some(Inside::Hook(sink, callback, number)) => sink.numbered(callback, number),
                Some(Inside::Dropped) | None => {}
            });
            if let Err(caught) = ran {
                self.0.borrow().wrong(format_args!(
                    "a callback inside a call, at place {delivered}, panicked where the recording holds none: {caught:?}"
                ));
                caught.resume();
            }
            self.0.borrow_mut().left_callback(delivered, outer);
        }
        // Held here, since the callbacks' own calls come through here too.
        if let Some((call, asked)) = unreturned {
            self.0.borrow().left_unreturned(call, asked);
        }
    }
}

/// What a callback delivered inside a call is delivered into.
enum Inside {
    /// A UI Automation handler's sink, with the event's number.
    Uia(
        Rc<ReplayedSink>,
        verbatim_windows_calls::api::UiaCallback<ObjectId>,
        NonZeroU64,
    ),
    /// A hook's sink, with the event's number.
    Hook(
        Rc<WinEventSink>,
        verbatim_windows_calls::api::MsaaCallback,
        NonZeroU64,
    ),
    /// None: the live one panicked, and its event was dropped.
    Dropped,
}

impl World {
    /// Moves the current turn to the callback delivered inside a call at
    /// its `delivered` line at `delivered`, and says what it is delivered
    /// into; none, listed, for a callback of a sink the replay never kept.
    fn entered_callback(&mut self, delivered: usize) -> Option<Inside> {
        let Some(Kind::Delivered(line)) = self.process.lines.get(delivered).map(|line| &line.kind)
        else {
            self.wrong(format_args!("no callback at place {delivered}"));
            return None;
        };
        let line = line.clone();
        let lines = self
            .turn
            .and_then(|turn| self.process.threads.get(&turn.thread))
            .map_or_else(Vec::new, |thread| thread.lines.clone());
        let Some(at) = lines.iter().position(|each| *each == delivered) else {
            self.wrong(format_args!(
                "a callback at place {delivered} inside a call of another thread's"
            ));
            return None;
        };
        self.reach(at);
        self.calling = Some(delivered);
        let number = self.number_of(delivered)?;
        let end = self.process.callback_end(delivered).unwrap_or(usize::MAX);
        let panicked = self
            .process
            .own_lines(&lines, at, |place| place >= end)
            .into_iter()
            .any(|place| {
                matches!(
                    self.process.lines.get(place).map(|line| &line.kind),
                    Some(Kind::Panic(_))
                )
            });
        if panicked {
            return Some(Inside::Dropped);
        }
        let sink = match line.callback {
            Callback::Uia(callback) => self
                .handlers
                .get(&line.to)
                .map(|sink| Inside::Uia(Rc::clone(sink), callback, number)),
            Callback::Msaa(callback) => self
                .hooks
                .get(&line.to)
                .map(|sink| Inside::Hook(Rc::clone(sink), callback, number)),
        };
        if sink.is_none() {
            self.wrong(format_args!(
                "a callback inside a call, of {}, which the replay never registered",
                line.to
            ));
        }
        sink
    }

    /// The event number of the callback whose `delivered` line is at
    /// `delivered`, which the replay gives it, as the live callback took
    /// it before its line was written; a number given before is a
    /// departure, an event delivered twice, and a line that is no
    /// `delivered` one a miss, none.
    pub fn number_of(&mut self, delivered: usize) -> Option<NonZeroU64> {
        let Some(Kind::Delivered(line)) = self.process.lines.get(delivered).map(|line| &line.kind)
        else {
            self.wrong(format_args!("no callback at place {delivered} to number"));
            return None;
        };
        let number = line.trace;
        if !self.numbered.insert(number) {
            self.differs(format_args!(
                "event {number} was delivered twice, the second at place {delivered}"
            ));
        }
        Some(number)
    }

    /// Moves the current turn past the lines of the callback delivered
    /// inside a call at its `delivered` line at `delivered`, to the line
    /// before the next callback inside the call, or before the call's
    /// answer; `outer`, the callback whose call it was delivered inside, if one
    /// made it, runs again.
    fn left_callback(&mut self, delivered: usize, outer: Option<usize>) {
        self.calling = outer;
        let Some(end) = self.process.callback_end(delivered) else {
            return;
        };
        self.ran.push(delivered);
        let last = self
            .turn
            .and_then(|turn| self.process.threads.get(&turn.thread))
            .and_then(|thread| thread.lines.iter().rposition(|place| *place < end));
        if let Some(last) = last {
            self.reach(last);
        }
    }
}

impl Source for Turns {
    /// Answers `call`, and delivers the callbacks delivered inside it at
    /// once, or, for a registration that takes a sink and made it, once the
    /// sink is kept (`handled`, `hooked`), since Windows held the sink
    /// before it ran them.
    ///
    /// The callbacks a registration that never returned had delivered inside
    /// it wait for its sink too, in `unanswered`.
    fn answer(&mut self, call: &Typed) -> Option<Json> {
        let answer = self.0.borrow_mut().typed(call);
        let takes_sink = match (call, &answer) {
            (Typed::Registration(registration), Some(answer)) => {
                registration.takes_sink()
                    && registration
                        .answered(answer)
                        .is_ok_and(|made| !made.is_empty())
            }
            (Typed::Registration(registration), None) => registration.takes_sink(),
            _ => false,
        };
        if !takes_sink {
            self.called_back();
        }
        answer
    }

    fn unparsed(&mut self, call: &Typed, error: &serde_json::Error) {
        self.0.borrow().wrong(format_args!(
            "{call:?}: its recorded answer does not read: {error}"
        ));
    }

    fn now(&mut self) -> Option<u64> {
        self.0.borrow_mut().now()
    }

    fn began(&mut self) -> Option<u64> {
        self.0.borrow().began()
    }

    fn undue(&mut self, due: u64) {
        self.0.borrow().differs(format_args!(
            "a step of the thread's timer before the replayed one's due, {due}"
        ));
    }

    fn hooked(&mut self, hook: ObjectId, sink: WinEventSink) {
        self.0.borrow_mut().hooks.insert(hook, Rc::new(sink));
        self.called_back();
    }

    fn handled(&mut self, handler: ObjectId, sink: ReplayedSink) {
        self.0.borrow_mut().handlers.insert(handler, Rc::new(sink));
        self.called_back();
    }

    /// Keeps the sink of a registration the recording holds no answer of
    /// under the id its own callbacks delivered inside it name, and delivers
    /// every one delivered there: Windows held it as it ran them, and the
    /// process ended before the call returned. Its own are those of an id the
    /// replay keeps no sink for, since Windows may run a handler added before
    /// inside the call too.
    fn unanswered(&mut self, sink: Unanswered) {
        let mut world = self.0.borrow_mut();
        let uia = matches!(sink, Unanswered::Uia(_));
        let own = world.inside.iter().find_map(|place| {
            let Kind::Delivered(delivered) = &world.process.lines.get(*place)?.kind else {
                return None;
            };
            let to = delivered.to;
            let own = match delivered.callback {
                Callback::Uia(_) => uia && !world.handlers.contains_key(&to),
                Callback::Msaa(_) => !uia && !world.hooks.contains_key(&to),
            };
            own.then_some(to)
        });
        match (own, sink) {
            (Some(to), Unanswered::Uia(sink)) => {
                drop(world.handlers.insert(to, Rc::new(sink)));
            }
            (Some(to), Unanswered::Hook(sink)) => drop(world.hooks.insert(to, Rc::new(sink))),
            // None of its own ran before the process ended.
            (None, _) => {}
        }
        drop(world);
        self.called_back();
    }

    fn handed(&self, route: Route, content: &serde_json::Value) {
        let _ = self.0.borrow_mut().match_send(route, content);
    }

    fn refused(&mut self) -> bool {
        self.0.borrow_mut().refused()
    }

    fn unwritten(&mut self, at: std::num::NonZeroU32) -> Option<std::io::Error> {
        self.0.borrow_mut().unwritten(at)
    }

    fn blob(&mut self, call: &Typed, hash: Hash) -> Option<Arc<[u8]>> {
        let world = self.0.borrow();
        let found = world.process.blobs.get(&hash).map(Arc::clone);
        if found.is_none() {
            world.wrong(format_args!(
                "{call:?}: its answer's blob {hash} is not in the recording"
            ));
        }
        found
    }
}
