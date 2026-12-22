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
    Asked, Call as Typed, Callback, Refusal, ReplayedSink, Source, WinEventSink,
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
    /// one was. Each hands on what it heard as it runs, matched among its own
    /// lines ([`World::match_send`]).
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
                Some(Inside::Hook(sink, callback, number)) => {
                    // Dropped where its line says so, and nothing is written of it.
                    let _dropped = sink.numbered(callback, number);
                }
                Some(Inside::Dropped) | None => {}
            });
            if let Err(caught) = ran {
                self.0.borrow().wrong(format_args!(
                    "a callback inside a call, at place {delivered}, panicked where the recording holds none: {caught:?}"
                ));
                // What catches it hands on by its own lines, no callback's.
                self.0.borrow_mut().calling = outer;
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
    /// Answers `call`, and delivers the callbacks delivered inside it, whether
    /// or not it returned: the sink of a registration is kept by then, as
    /// Windows held it before it ran them.
    fn answer(&mut self, call: &Typed) -> Option<Json> {
        let answer = self.0.borrow_mut().typed(call);
        self.called_back();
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

    fn timer(&mut self, due: u64) -> bool {
        self.0.borrow().timer(due)
    }

    fn due(&mut self, due: Option<u64>) -> bool {
        self.0.borrow_mut().due(due)
    }

    fn hooked(&mut self, hook: ObjectId, sink: WinEventSink) {
        self.0.borrow_mut().hooks.insert(hook, Rc::new(sink));
    }

    fn handled(&mut self, handler: ObjectId, sink: ReplayedSink) {
        self.0.borrow_mut().handlers.insert(handler, Rc::new(sink));
    }

    fn registering(&mut self, asked: &Asked) -> Option<ObjectId> {
        self.0.borrow_mut().registering(asked)
    }

    fn handed(&self, route: Route, content: &serde_json::Value) -> Option<NonZeroU64> {
        self.0.borrow_mut().match_send(route, content)
    }

    fn refused(&mut self) -> bool {
        self.0.borrow_mut().refused().is_some()
    }

    fn dropped(&mut self) -> Option<Refusal> {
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
