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
use super::cursor::Within;

/// A process's world as the source of its typed calls' answers, which
/// every platform of the process shares.
#[derive(Clone, Debug)]
pub struct Turns(pub Rc<RefCell<World>>);

impl Turns {
    /// Delivers the callback whose `delivered` line is at `delivered`, as
    /// Windows ran it on the thread of the call it is inside, before that
    /// returned, with the event number its line holds. Its own calls and what it
    /// hands on are the thread's next lines.
    ///
    /// Each delivery runs under the replay's catch: a panic in it is listed as a
    /// miss before it unwinds on, so that the catch of a job or a registration
    /// item around the call, which the recording holds panicking, cannot take it
    /// for its own (Claude, 2026-12-20).
    fn called_back(&self, delivered: usize) {
        let into = self.0.borrow_mut().entered_callback(delivered);
        let ran = crate::caught::catching(|| match into {
            Some(Inside::Uia(sink, callback, number)) => sink.deliver(callback, number),
            Some(Inside::Hook(sink, callback, number)) => {
                // Dropped where its line says so, and nothing is written of it.
                let _dropped = sink.numbered(callback, number);
            }
            None => {}
        });
        if let Err(caught) = ran {
            self.0.borrow_mut().stops(format_args!(
                "a callback inside a call, at place {delivered}, panicked where the recording holds none: {caught:?}"
            ));
            caught.resume();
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
}

impl World {
    /// What the callback delivered inside a call at its `delivered` line at
    /// `delivered` is delivered into; none for one whose event the live
    /// thread's panic dropped, and, listed, for one of a sink the replay never
    /// kept.
    fn entered_callback(&mut self, delivered: usize) -> Option<Inside> {
        let Some(Kind::Delivered(line)) = self.process.lines.get(delivered).map(|line| &line.kind)
        else {
            self.stops(format_args!("no callback at place {delivered}"));
            return None;
        };
        let line = line.clone();
        let number = self.number_of(delivered)?;
        let sink = match line.callback {
            Callback::Uia(callback) => self
                .handler_sink(line.to)
                .map(|sink| Inside::Uia(sink, callback, number)),
            Callback::Msaa(callback) => self
                .hook_sink(line.to)
                .map(|sink| Inside::Hook(sink, callback, number)),
        };
        if sink.is_none() {
            self.stops(format_args!(
                "a callback inside a call, of {}, which the replay never registered",
                line.to
            ));
        }
        sink
    }

    /// The event number of the callback whose `delivered` line, the current
    /// turn's, is at `delivered`, which the replay gives it, as the live callback
    /// took it before its line was written; a number given before is a
    /// departure, an event delivered twice. None for a callback that panicked
    /// live, by its `panic` line: its event is dropped undelivered, and the turn
    /// goes on past that line.
    pub fn number_of(&mut self, delivered: usize) -> Option<NonZeroU64> {
        let Some(Kind::Delivered(line)) = self.process.lines.get(delivered).map(|line| &line.kind)
        else {
            self.stops(format_args!("no callback at place {delivered} to number"));
            return None;
        };
        let number = line.trace;
        if !self.numbered.insert(number) {
            self.differs(format_args!(
                "event {number} was delivered twice, the second at place {delivered}"
            ));
        }
        let Some(panic) = self.process.dropped(delivered) else {
            return Some(number);
        };
        self.now_at()?.drop_callback(panic);
        None
    }
}

impl Source for Turns {
    /// Answers `call`, once each callback that ran inside it is delivered: the
    /// sink of a registration is kept by then, as Windows held it before it ran
    /// them.
    fn answer(&mut self, call: &Typed) -> Option<Json> {
        let number = self.0.borrow_mut().called(call)?;
        loop {
            let next = self.0.borrow_mut().within(number, call)?;
            match next {
                Within::Returned(answer) => return Some(answer),
                Within::Calls(delivered) => {
                    let place = self.0.borrow().process.place(delivered.get());
                    self.called_back(place?);
                }
            }
        }
    }

    fn unparsed(&mut self, call: &Typed, error: &serde_json::Error) {
        self.0.borrow_mut().stops(format_args!(
            "{call:?}: its recorded answer does not read: {error}"
        ));
    }

    fn now(&mut self) -> Option<u64> {
        self.0.borrow_mut().now()
    }

    fn began(&mut self) -> Option<u64> {
        self.0.borrow_mut().began()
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
        let mut world = self.0.borrow_mut();
        let found = world.process.blobs.get(&hash).map(Arc::clone);
        if found.is_none() {
            world.stops(format_args!(
                "{call:?}: its answer's blob {hash} is not in the recording"
            ));
        }
        found
    }
}
