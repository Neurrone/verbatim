//! One process's recorded world, as the replay answers its calls from it
//! (`docs/design/recording.md`, section 5.1): the turn each of its threads
//! is in, which call and clock lines each turn has used, the runtime ids
//! its elements were read to have, and the registrations the replay made
//! with their recorded ids.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use verbatim_model::WindowHandle;
use verbatim_model::peer::{FollowGroup, RequestNumber};
use verbatim_raw::ObjectId;
use verbatim_raw::raw::Raw;
use verbatim_reader_rules_rewrite::answers::{self, Api};
use verbatim_reader_rules_rewrite::bench::Element;
use verbatim_reader_rules_rewrite::bench::Registrar;
use verbatim_reader_rules_rewrite::platform::{Call, CallError};
use verbatim_recording::api::uia::UiaCall;
use verbatim_recording::api::{Call as Typed, Copies, Source, WinEventSink};
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Json, Kind};

use crate::judge::Judge;
use crate::recording::{Process, Role, begins_turn};

/// What a recorded registration was made for, by its recorded id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// The listener's registration over the desktop.
    Desktop,
    /// An outpost's follow under request `number`, of an element whose
    /// nearest window is `window`, in `group`.
    Follow {
        /// The follow's request.
        number: RequestNumber,
        /// The element's nearest window.
        window: WindowHandle,
        /// Its group.
        group: FollowGroup,
    },
}

/// Where a thread is in its recorded lines: the turn it is replaying.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// The thread.
    thread: ThreadNo,
    /// The place in its lines of the last line it used.
    at: usize,
    /// The place in its lines of its next turn's first line, or its end.
    limit: usize,
    /// The turn's time, given to a clock read it has no `clock` line for.
    time: u64,
}

/// One process's world.
#[derive(Debug)]
pub struct World {
    process: Rc<Process>,
    turn: Option<Turn>,
    /// The call lines answered, and the hand-offs matched, by place.
    used: BTreeSet<usize>,
    /// Each untyped call's place, by its kind and arguments, in log order.
    // TODO(replay): the untyped lines go as the hook's filter, the
    // registrations, Core's windows and the shells' starts move behind the
    // API traits (the amendment's "Callbacks" and "The shells' neutral
    // halves").
    calls: HashMap<(String, String), Vec<usize>>,
    /// Each typed call, with its objects named by the reference each was
    /// first received as, by place in log order.
    typed: Vec<(usize, Typed)>,
    /// Each element's runtime id, as a recorded read gave it.
    runtime_ids: HashMap<ObjectId, Raw>,
    /// The registrations made, by recorded id.
    routes: BTreeMap<u64, Route>,
    /// The sinks of the hooks the replay set, by each hook's recorded id.
    hooks: BTreeMap<ObjectId, Rc<WinEventSink>>,
    judge: Rc<RefCell<Judge>>,
    /// The thread whose turns run on from where its last one stopped: Core's,
    /// which reads its clock for its timer's check before the `take` of a
    /// message it was woken with (`serve` in `verbatim-core-shell`), so its
    /// lines are used in order across the turns' bounds.
    on_from_last: Option<ThreadNo>,
}

impl World {
    /// The world of `process`, whose misses and departures `judge` lists.
    #[must_use]
    pub fn new(process: Rc<Process>, judge: Rc<RefCell<Judge>>) -> Self {
        let mut calls: HashMap<(String, String), Vec<usize>> = HashMap::new();
        let mut runtime_ids = HashMap::new();
        let mut typed = Vec::new();
        let mut copies = Copies::default();
        for (place, line) in process.lines.iter().enumerate() {
            if let Kind::Copy(copied) = &line.kind {
                copies.add(copied.object, copied.of);
            }
            if let Kind::Typed(verbatim_recording::line::Typed(call)) = &line.kind {
                let call = call.by_origin(&copies);
                if let Typed::Uia(UiaCall::RuntimeId { element }) = &call
                    && let Some(answer) = process.answer_of(place)
                    && let Some(Kind::Returned(returned)) =
                        process.lines.get(answer).map(|line| &line.kind)
                    && let Ok(Ok(id)) =
                        serde_json::from_str::<Result<Vec<i32>, i32>>(returned.answer.text())
                {
                    // As the registration's line writes the element's
                    // runtime id.
                    let id = id.into_iter().map(|part| Raw::Int(i64::from(part)));
                    runtime_ids
                        .entry(*element)
                        .or_insert_with(|| Raw::List(id.collect()));
                }
                typed.push((place, call));
            }
            let Kind::Call(call) = &line.kind else {
                continue;
            };
            calls
                .entry((call.kind.clone(), key(&call.args)))
                .or_default()
                .push(place);
            if call.kind == "uia runtime id"
                && let [Raw::Object(object)] = call.args.as_slice()
                && let Some(answer) = process.answer_of(place)
                && let Some(Kind::Answer(answer)) = process.lines.get(answer).map(|line| &line.kind)
            {
                runtime_ids
                    .entry(*object)
                    .or_insert_with(|| answer.result.clone());
            }
        }
        Self {
            process,
            turn: None,
            used: BTreeSet::new(),
            calls,
            typed,
            runtime_ids,
            routes: BTreeMap::new(),
            hooks: BTreeMap::new(),
            judge,
            on_from_last: None,
        }
    }

    /// The process.
    #[must_use]
    pub fn process(&self) -> &Process {
        &self.process
    }

    /// Enters the turn of `thread` that its line at `place` begins, or,
    /// with a run of lines that begin turns there, the last of them, since
    /// a thread takes all it was woken with before it steps any.
    pub fn enter(&mut self, thread: ThreadNo, place: usize) {
        let Some(lines) = self
            .process
            .threads
            .get(&thread)
            .map(|thread| &thread.lines)
        else {
            return;
        };
        let Some(mut at) = lines.iter().position(|each| *each == place) else {
            return;
        };
        let batched = |world: &Self, at: usize| {
            world
                .line(lines, at)
                .is_some_and(|line| matches!(line.kind, Kind::Take(_) | Kind::Key(_)))
        };
        while batched(self, at) && batched(self, at.saturating_add(1)) {
            at = at.saturating_add(1);
        }
        let limit = self.limit(lines, at);
        let time = self.line(lines, at).map_or(0, |line| line.t);
        let at = match self.turn {
            Some(last) if self.on_from_last == Some(thread) && last.thread == thread => {
                last.at.min(at)
            }
            Some(_) | None => at,
        };
        self.turn = Some(Turn {
            thread,
            at,
            limit,
            time,
        });
    }

    /// Whether `thread`'s current turn has gone past its line at `place`.
    #[must_use]
    pub fn consumed(&self, thread: ThreadNo, place: usize) -> bool {
        let Some(turn) = self.turn.filter(|turn| turn.thread == thread) else {
            return false;
        };
        let at = self
            .process
            .threads
            .get(&thread)
            .and_then(|thread| thread.lines.iter().position(|each| *each == place));
        at.is_some_and(|at| at <= turn.at)
    }

    /// Whether the line before `place` on the current turn's thread is a
    /// clock read not yet used.
    #[must_use]
    pub fn clock_before(&self, place: usize) -> bool {
        let Some(turn) = self.turn else {
            return false;
        };
        let Some(lines) = self
            .process
            .threads
            .get(&turn.thread)
            .map(|thread| &thread.lines)
        else {
            return false;
        };
        let Some(at) = lines.iter().position(|each| *each == place) else {
            return false;
        };
        let Some(before) = at.checked_sub(1) else {
            return false;
        };
        before > turn.at
            && self
                .line(lines, before)
                .is_some_and(|line| matches!(line.kind, Kind::Clock(_)))
    }

    /// Begins a turn of `thread` at its first line, for the calls it made
    /// as it started, before any input.
    pub fn from_start(&mut self, thread: ThreadNo) {
        let Some(lines) = self
            .process
            .threads
            .get(&thread)
            .map(|thread| &thread.lines)
        else {
            return;
        };
        let limit = self.limit(lines, 0);
        let time = self.line(lines, 0).map_or(0, |line| line.t);
        self.turn = Some(Turn {
            thread,
            at: 0,
            limit,
            time,
        });
    }

    /// The sink of the hook the recording names `hook`, as the replay set
    /// it.
    #[must_use]
    pub fn hook_sink(&self, hook: ObjectId) -> Option<Rc<WinEventSink>> {
        self.hooks.get(&hook).cloned()
    }

    /// Makes `thread`'s turns run on from where its last one stopped.
    pub fn on_from_last(&mut self, thread: ThreadNo) {
        self.on_from_last = Some(thread);
    }

    /// Goes on with `thread`'s current turn, as a wake of Core's own timer
    /// does, between two turns of its recorded inputs.
    pub fn resume(&mut self, thread: ThreadNo, time: u64) {
        if let Some(turn) = self.turn
            && turn.thread == thread
        {
            self.turn = Some(Turn { time, ..turn });
            return;
        }
        let Some(lines) = self
            .process
            .threads
            .get(&thread)
            .map(|thread| &thread.lines)
        else {
            return;
        };
        let limit = self.limit(lines, 0);
        self.turn = Some(Turn {
            thread,
            at: 0,
            limit,
            time,
        });
    }

    fn line<'a>(
        &'a self,
        lines: &[usize],
        at: usize,
    ) -> Option<&'a verbatim_recording::line::Line> {
        self.process.lines.get(*lines.get(at)?)
    }

    /// The place of the first line after `at` that begins a turn. On
    /// Core's thread only a `take` does: the hook's `key` records are
    /// written as Core takes them, and at its exit after its last step.
    fn limit(&self, lines: &[usize], at: usize) -> usize {
        let after = at.saturating_add(1);
        let core = self.on_from_last.is_some();
        lines
            .iter()
            .enumerate()
            .skip(after)
            .find(|(_, place)| {
                self.process.lines.get(**place).is_some_and(|line| {
                    if core {
                        matches!(line.kind, Kind::Take(_))
                    } else {
                        begins_turn(&line.kind)
                    }
                })
            })
            .map_or(lines.len(), |(at, _)| at)
    }

    /// The thread's lines in the current turn after the last one used,
    /// each with its place in the thread's lines.
    fn ahead(&self) -> Vec<(usize, usize)> {
        let Some(turn) = self.turn else {
            return Vec::new();
        };
        let Some(thread) = self.process.threads.get(&turn.thread) else {
            return Vec::new();
        };
        let after = turn.at.saturating_add(1);
        thread
            .lines
            .iter()
            .copied()
            .enumerate()
            .take(turn.limit)
            .skip(after)
            .collect()
    }

    /// Moves the current turn on to its line at `at`.
    fn reach(&mut self, at: usize) {
        if let Some(turn) = &mut self.turn {
            turn.at = at;
        }
    }

    /// The recorded answer of the call at `place`, or a miss when it never
    /// returned.
    fn answered(&mut self, place: usize, kind: &str) -> Option<Raw> {
        self.used.insert(place);
        let answer = self.process.answer_of(place);
        if let Some(Kind::Answer(answer)) = answer
            .and_then(|answer| self.process.lines.get(answer))
            .map(|line| &line.kind)
        {
            return Some(answer.result.clone());
        }
        self.judge.borrow_mut().miss(
            &self.process.id,
            format_args!("{kind}: its recorded call never returned"),
        );
        None
    }

    /// Matches a hand-off `content` that `thread` gave to the first of its
    /// recorded `send` lines with the same content not yet matched; failing
    /// that, to its first not yet matched, listed as a departure. Says the
    /// line's place.
    pub fn match_send(&mut self, thread: ThreadNo, content: &serde_json::Value) -> Option<usize> {
        let lines = self
            .process
            .threads
            .get(&thread)
            .map(|thread| thread.lines.clone())?;
        let sends: Vec<(usize, serde_json::Value)> = lines
            .iter()
            .filter(|place| !self.used.contains(place))
            .filter_map(|place| {
                let text = crate::recording::hand_of(&self.process.lines.get(*place)?.kind)?;
                Some((*place, serde_json::from_str(text).ok()?))
            })
            .collect();
        if let Some((place, _)) = sends.iter().find(|(_, sent)| sent == content) {
            self.used.insert(*place);
            return Some(*place);
        }
        let (place, recorded) = sends.into_iter().next()?;
        self.used.insert(place);
        self.judge.borrow_mut().departure(
            &self.process.id,
            format_args!(
                "a hand-off differs from its recorded one: replayed {content}, recorded {recorded}"
            ),
        );
        Some(place)
    }

    /// The recorded id of the first registration call of `kind` on the
    /// registration thread, not yet used, whose arguments `matches`, with
    /// its answer: success, a failure, or a miss.
    fn registration(
        &mut self,
        kind: &str,
        matches: impl Fn(&[Raw]) -> bool,
    ) -> Option<(u64, Call<()>)> {
        let thread = self
            .process
            .threads
            .values()
            .find(|thread| thread.role == Role::Registration)?;
        let found = thread.lines.iter().copied().find(|place| {
            !self.used.contains(place)
                && self.process.lines.get(*place).is_some_and(|line| {
                    matches!(&line.kind, Kind::Call(call) if call.kind == kind && matches(&call.args))
                })
        })?;
        let Some(Kind::Call(call)) = self.process.lines.get(found).map(|line| &line.kind) else {
            return None;
        };
        let Some(Raw::Uint(id)) = call.args.first().cloned() else {
            return None;
        };
        let answer = self.answered(found, kind)?;
        let made = if let Raw::Hresult(code) = answer {
            Err(answers::failure(Api::Uia, code, || false))
        } else if answer == Raw::Null {
            Ok(())
        } else {
            self.judge.borrow_mut().miss(
                &self.process.id,
                format_args!("{kind}: answered {answer:?}"),
            );
            Err(CallError::Gone)
        };
        Some((id, made))
    }

    /// Where a callback of registration `id` goes.
    #[must_use]
    pub fn route(&self, id: u64) -> Option<Route> {
        self.routes.get(&id).copied()
    }

    /// Lists a miss of this process.
    pub fn miss(&self, what: impl std::fmt::Display) {
        self.judge.borrow_mut().miss(&self.process.id, what);
    }

    /// Lists a departure of this process.
    pub fn departure(&self, what: impl std::fmt::Display) {
        self.judge.borrow_mut().departure(&self.process.id, what);
    }
}

/// Arguments as the key of the calls made with them.
fn key(args: &[Raw]) -> String {
    format!("{args:?}")
}

impl World {
    /// The recorded raw answer to an untyped call of `kind` made now with
    /// `args`; `None` for a miss, which it lists.
    pub fn answer(&mut self, kind: &str, args: &[Raw]) -> Option<Raw> {
        let ahead = self.ahead();
        let found = ahead.into_iter().find(|(_, place)| {
            !self.used.contains(place)
                && self.process.lines.get(*place).is_some_and(|line| {
                    matches!(&line.kind, Kind::Call(call) if call.kind == kind && call.args == args)
                })
        });
        if let Some((at, place)) = found {
            self.reach(at);
            return self.answered(place, kind);
        }
        let key = (kind.to_owned(), key(args));
        let earliest = self.calls.get(&key).and_then(|places| {
            places
                .iter()
                .copied()
                .find(|place| !self.used.contains(place))
        });
        if let Some(place) = earliest {
            self.judge.borrow_mut().departure(
                &self.process.id,
                format_args!("{kind} {} was answered outside its turn", key.1),
            );
            return self.answered(place, kind);
        }
        self.judge
            .borrow_mut()
            .miss(&self.process.id, format_args!("{kind} {}", key.1));
        None
    }

    /// A clock read made now: the turn's next `clock` line.
    pub fn now(&mut self) -> u64 {
        let ahead = self.ahead();
        let clock = ahead.into_iter().find_map(|(at, place)| {
            if let Some(Kind::Clock(clock)) = self.process.lines.get(place).map(|line| &line.kind) {
                Some((at, clock.us))
            } else {
                None
            }
        });
        if let Some((at, us)) = clock {
            self.reach(at);
            return us;
        }
        let time = self.turn.map_or(0, |turn| turn.time);
        self.judge.borrow_mut().departure(
            &self.process.id,
            format_args!("a clock read its turn has no clock line for, at {time}"),
        );
        time
    }

    /// Lists a recorded answer of `kind` whose shape no parse takes.
    pub fn unparsed(&mut self, kind: &str, answer: &Raw) {
        self.judge.borrow_mut().miss(
            &self.process.id,
            format_args!("{kind}: no parse takes its answer {answer:?}"),
        );
    }

    /// The recorded answer to the typed `call` made now: the turn's next
    /// unused recorded call equal to it; failing that, the earliest unused
    /// one, listed as a departure; failing that, none, listed as a miss
    /// (`docs/design/recording.md`, section 5.1).
    pub fn typed(&mut self, call: &Typed) -> Option<Json> {
        let equal = |world: &Self, place: usize| {
            !world.used.contains(&place)
                && world
                    .typed
                    .binary_search_by_key(&place, |(each, _)| *each)
                    .ok()
                    .and_then(|at| world.typed.get(at))
                    .is_some_and(|(_, recorded)| recorded == call)
        };
        let found = self
            .ahead()
            .into_iter()
            .find(|(_, place)| equal(self, *place));
        let place = if let Some((at, place)) = found {
            self.reach(at);
            place
        } else {
            let earliest = self
                .typed
                .iter()
                .map(|(place, _)| *place)
                .find(|place| equal(self, *place));
            let Some(place) = earliest else {
                self.judge
                    .borrow_mut()
                    .miss(&self.process.id, format_args!("{call:?}"));
                return None;
            };
            self.judge.borrow_mut().departure(
                &self.process.id,
                format_args!("{call:?} was answered outside its turn"),
            );
            place
        };
        self.used.insert(place);
        let answer = self.process.answer_of(place);
        if let Some(Kind::Returned(returned)) = answer
            .and_then(|answer| self.process.lines.get(answer))
            .map(|line| &line.kind)
        {
            return Some(returned.answer.clone());
        }
        self.judge.borrow_mut().miss(
            &self.process.id,
            format_args!("{call:?}: its recorded call never returned"),
        );
        None
    }
}

/// A process's world as the source of its typed calls' answers, which
/// every platform of the process shares.
#[derive(Clone, Debug)]
pub struct Turns(pub Rc<RefCell<World>>);

impl Source for Turns {
    fn answer(&mut self, call: &Typed) -> Option<Json> {
        self.0.borrow_mut().typed(call)
    }

    fn unparsed(&mut self, call: &Typed, error: &serde_json::Error) {
        self.0.borrow().miss(format_args!(
            "{call:?}: its recorded answer does not read: {error}"
        ));
    }

    fn now(&mut self) -> u64 {
        self.0.borrow_mut().now()
    }

    fn hooked(&mut self, hook: ObjectId, sink: WinEventSink) {
        self.0.borrow_mut().hooks.insert(hook, Rc::new(sink));
    }
}

impl Registrar for World {
    fn desktop(&mut self) -> Call<()> {
        let Some((id, focus)) = self.registration("uia add focus changed event handler", |_| true)
        else {
            self.judge.borrow_mut().miss(
                &self.process.id,
                "the desktop's registration, which the recording lacks",
            );
            return Err(CallError::Gone);
        };
        self.routes.insert(id, Route::Desktop);
        focus?;
        // The desktop's global events are its one group, under the same id.
        let group = self.registration("uia add event handler group", |args| {
            args.first() == Some(&Raw::Uint(id))
        });
        if let Some((_, made)) = group {
            made
        } else {
            self.judge.borrow_mut().miss(
                &self.process.id,
                "the desktop's event group, which the recording lacks",
            );
            Err(CallError::Gone)
        }
    }

    fn follow(
        &mut self,
        number: RequestNumber,
        element: &Element,
        window: WindowHandle,
        group: FollowGroup,
    ) -> Call<()> {
        let Some(runtime_id) = self.runtime_ids.get(element).cloned() else {
            self.judge.borrow_mut().miss(
                &self.process.id,
                format_args!("a follow of {element}, whose runtime id the recording never read"),
            );
            return Err(CallError::Gone);
        };
        let made = self.registration("uia add event handler group", |args| {
            args.get(1) == Some(&runtime_id)
        });
        let Some((id, made)) = made else {
            self.judge.borrow_mut().miss(
                &self.process.id,
                format_args!("a follow of {element}, which the recording never registered"),
            );
            return Err(CallError::Gone);
        };
        self.routes.insert(
            id,
            Route::Follow {
                number,
                window,
                group,
            },
        );
        made
    }

    fn unfollow(&mut self, number: RequestNumber) {
        self.routes.retain(
            |_, route| !matches!(route, Route::Follow { number: each, .. } if *each == number),
        );
    }
}

#[cfg(test)]
mod tests;
