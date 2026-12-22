//! What a world's threads hand on and write to their pipes, each held
//! against its recorded `send`.

use std::num::{NonZeroU32, NonZeroU64};

use verbatim_recording::ids::{PipePlace, ThreadNo};
use verbatim_recording::line::{Kind, Sent, Unwritten};
use verbatim_windows_calls::api::route::Route;

use super::World;
use crate::judge::Lack;
use crate::recording::Role;

impl World {
    /// Matches the hand-off `content` on `route`, made now, to the first
    /// recorded `send` not yet matched of what makes it: the callback running
    /// inside a call, by its own lines, or the turn, its calls' callbacks'
    /// aside. A thread hands on in its own order, so a hand-off is
    /// matched by its place, and a route or content that differs is a
    /// departure of that hand-off. On Core's thread it is the first on its
    /// route, since what Core hands speech, and what is posted there from
    /// outside its turns, are matched otherwise or by nothing. One the turn
    /// holds none for is lacking.
    /// Says the line's number.
    pub fn match_send(&mut self, route: Route, content: &serde_json::Value) -> Option<NonZeroU64> {
        let matched = self.matched(route, content);
        if matched.is_none() {
            self.lacks(Lack::HandOff(content.clone()));
        }
        matched
    }

    /// [`World::match_send`]'s matching: none where the lines hold no hand-off
    /// not yet matched.
    fn matched(&mut self, route: Route, content: &serde_json::Value) -> Option<NonZeroU64> {
        let on = |place: usize| match self.process.lines.get(place).map(|line| &line.kind) {
            Some(Kind::Send(Sent::Hand { route, .. })) => Some(*route),
            _ => None,
        };
        let thread = self
            .turn
            .and_then(|turn| self.process.threads.get(&turn.thread));
        let core = thread.is_some_and(|thread| thread.role == Role::Core);
        let sends = self.hand_offs(self.calling);
        let mut sends = sends.iter();
        let (place, recorded) = sends.find(|(place, _)| !core || on(*place) == Some(route))?;
        let on = on(*place);
        self.used.insert(*place);
        if recorded != content || on != Some(route) {
            self.differs(format_args!(
                "a hand-off differs from its recorded one: replayed {content} on {route:?}, \
                 recorded {recorded} on {on:?}"
            ));
        }
        NonZeroU64::new(*self.process.numbers.get(*place)?)
    }

    /// Uses the turn's first `send` of a hand-off not yet matched whose
    /// content `is` says, and gives its content, if it holds one: for what
    /// the replay's Core hands on in a form the replay does not write whole,
    /// or to another thread than its own.
    pub fn claim_send(
        &mut self,
        is: impl Fn(&serde_json::Value) -> bool,
    ) -> Option<serde_json::Value> {
        let sends = self.hand_offs(None);
        let (place, sent) = sends.into_iter().find(|(_, sent)| is(sent))?;
        self.used.insert(place);
        Some(sent)
    }

    /// The hand-offs of the current turn not yet matched, each with the
    /// place of its `send`, in order: the turn's own, or those of the callback
    /// delivered inside one of its calls at `inside`.
    fn hand_offs(&self, inside: Option<usize>) -> Vec<(usize, serde_json::Value)> {
        let Some(turn) = self.turn else {
            return Vec::new();
        };
        let Some(lines) = self
            .process
            .threads
            .get(&turn.thread)
            .map(|thread| &thread.lines)
        else {
            return Vec::new();
        };
        let end = lines.get(turn.limit).copied().unwrap_or(usize::MAX);
        let callback =
            inside.and_then(|delivered| Some((delivered, self.process.callback_end(delivered)?)));
        let own: Vec<usize> = if let Some((delivered, end)) = callback {
            let at = lines
                .iter()
                .position(|place| *place == delivered)
                .unwrap_or(lines.len());
            self.process.own_lines(lines, at, |place| place >= end)
        } else {
            let first = lines.get(turn.from).copied();
            let own = self
                .process
                .own_lines(lines, turn.from, |place| place >= end);
            first.into_iter().chain(own).collect()
        };
        own.iter()
            .filter(|place| !self.used.contains(place))
            .filter_map(|place| Some((*place, self.sent(*place)?)))
            .collect()
    }

    /// Uses the turn's `send` of the message at `at`, made now by Core; one
    /// the turn holds none for is lacking.
    pub fn match_pipe_send(&mut self, at: PipePlace) {
        let ahead = self.ahead();
        let found = ahead.into_iter().find(|(_, place)| {
            matches!(self.process.lines.get(*place).map(|line| &line.kind),
                Some(Kind::Send(Sent::Pipe(sent))) if *sent == at)
        });
        match found {
            Some((_, place)) => {
                self.used.insert(place);
            }
            None => self.lacks(Lack::ToReader(at)),
        }
    }

    /// The place on its pipe, as the replayed shell counted it, of each
    /// message to Core the replay made since this was last asked, in order,
    /// each judged against its recorded `send` as it was made; none for one
    /// whose `send` the turn lacks, which no live reader wrote.
    pub fn wrote(&mut self) -> Vec<Option<NonZeroU32>> {
        std::mem::take(&mut self.wrote)
    }

    /// Whether `thread`'s turn that its line at `place` begins holds a
    /// recorded `send` not yet matched whose content is `content`: the
    /// evidence that the live thread caught a panic there and handed its
    /// root the item its catch makes.
    #[must_use]
    pub fn holds_send_in_turn(
        &self,
        (thread, place): (ThreadNo, usize),
        content: &serde_json::Value,
    ) -> bool {
        self.turn_of(thread, place).into_iter().any(|place| {
            !self.used.contains(&place) && self.sent(place).is_some_and(|sent| sent == *content)
        })
    }

    /// The content of the hand-off the `send` line at `place` gave;
    /// none for another line.
    pub(crate) fn sent(&self, place: usize) -> Option<serde_json::Value> {
        let text = crate::recording::hand_of(&self.process.lines.get(place)?.kind)?;
        serde_json::from_str(text).ok()
    }

    /// How a write to Core made now at the place `at`, as the replayed shell
    /// counted it, ended: it takes the turn's next unused pipe `send` line,
    /// and departs where that line's place is another, so that a replay that
    /// sent one message more or fewer before is found by the place, not
    /// trusted from the line; when the thread's line after it is the
    /// `unwritten` line of that write failing as it was made, the turn moves
    /// on to it and its error is given. A write the turn holds no `send` for
    /// is lacking.
    pub fn unwritten(&mut self, at: NonZeroU32) -> Option<std::io::Error> {
        let ahead = self.ahead();
        let kind = |place: usize| self.process.lines.get(place).map(|line| &line.kind);
        let found = ahead.iter().find_map(|(at, place)| {
            let Some(Kind::Send(Sent::Pipe(sent))) = kind(*place) else {
                return None;
            };
            (!self.used.contains(place)).then_some((*at, *place, sent.place))
        });
        let Some((line, place, sent)) = found else {
            self.lacks(Lack::ToCore);
            self.wrote.push(None);
            return None;
        };
        if sent != at {
            self.differs(format_args!(
                "a message to Core at place {at} was recorded at place {sent}"
            ));
        }
        let after = ahead
            .iter()
            .copied()
            .find(|(each, _)| *each == line.saturating_add(1));
        let failed = after.and_then(|(next, failed)| match kind(failed) {
            Some(Kind::Unwritten(Unwritten::Sending { error, .. })) => {
                Some((next, failed, error.error()))
            }
            Some(_) | None => None,
        });
        self.used.insert(place);
        let Some((next, failed, error)) = failed else {
            self.wrote.push(Some(at));
            return None;
        };
        self.used.insert(failed);
        self.reach(next);
        Some(error)
    }
}
