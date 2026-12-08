//! A run's choices: drawn from one random stream for each component, so a
//! change in one reshuffles no other, and kept in a list that replays the
//! run and shrinks.

use std::collections::BTreeMap;
use std::fmt;
use std::num::{NonZeroU32, NonZeroU64};
use std::str::FromStr;

/// A component that chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Stream {
    /// The order of what is due together, across the pipes.
    Order,
    /// The user's and the applications' acts.
    Script,
    /// The processes' and the applications' ends.
    Ends,
    /// Core's shell.
    Shell,
    /// The listener.
    Listener,
    /// The outposts.
    Outposts,
    /// Core's shell, as it opens programs and launches children.
    Starts,
    /// The speech process.
    Speech,
}

const STREAMS: [(Stream, &str); 8] = [
    (Stream::Order, "order"),
    (Stream::Script, "script"),
    (Stream::Ends, "ends"),
    (Stream::Shell, "shell"),
    (Stream::Listener, "listener"),
    (Stream::Outposts, "outposts"),
    (Stream::Starts, "starts"),
    (Stream::Speech, "speech"),
];

/// A run's choices, by the component that made them. 0 is each choice's
/// plainest, and what a list that has run out gives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choices(BTreeMap<Stream, Vec<u32>>);

impl fmt::Display for Choices {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut between = "";
        for (stream, name) in STREAMS {
            if let Some(list) = self.0.get(&stream) {
                let list: Vec<String> = list.iter().map(u32::to_string).collect();
                write!(formatter, "{between}{name} {}", list.join(" "))?;
                between = ", ";
            }
        }
        Ok(())
    }
}

impl FromStr for Choices {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let mut choices = Self::default();
        for part in text.split(", ").filter(|part| !part.is_empty()) {
            let mut words = part.split(' ');
            let name = words.next().unwrap_or_default();
            let stream = STREAMS.iter().find(|(_, each)| *each == name);
            let (stream, _) = stream.ok_or_else(|| format!("no component is named {name}"))?;
            let list = words.map(|word| {
                word.parse()
                    .map_err(|_error| format!("{word} is no number"))
            });
            choices.0.insert(*stream, list.collect::<Result<_, _>>()?);
        }
        Ok(choices)
    }
}

impl Choices {
    /// The same with one list changed, and none ending in a 0.
    fn with(&self, stream: Stream, change: impl FnOnce(&mut Vec<u32>)) -> Self {
        let mut changed = self.clone();
        if let Some(list) = changed.0.get_mut(&stream) {
            change(list);
        }
        changed.trimmed()
    }

    fn trimmed(mut self) -> Self {
        for list in self.0.values_mut() {
            while list.last() == Some(&0) {
                list.pop();
            }
        }
        self.0.retain(|_, list| !list.is_empty());
        self
    }

    /// The smallest choices found that still fail as `fails` says, by
    /// deleting and lowering them. `fails` says nothing once it is to stop.
    pub(crate) fn shrunk(self, fails: impl Fn(&Self) -> Option<bool>) -> Self {
        let mut least = self.trimmed();
        loop {
            let before = least.clone();
            for (stream, _) in STREAMS {
                let Some(()) = least
                    .delete(stream, &fails)
                    .and_then(|()| least.lower(stream, &fails))
                else {
                    return least;
                };
            }
            if least == before {
                return least;
            }
        }
    }

    fn len(&self, stream: Stream) -> usize {
        self.0.get(&stream).map_or(0, Vec::len)
    }

    fn delete(&mut self, stream: Stream, fails: impl Fn(&Self) -> Option<bool>) -> Option<()> {
        let mut size = self.len(stream).next_power_of_two();
        while size > 0 {
            let mut end = self.len(stream);
            while end > 0 {
                let start = end.saturating_sub(size);
                let less = self.with(stream, |list| drop(list.drain(start..end)));
                // One act's choices are few, and start at any place.
                let next = if size <= 16 {
                    end.saturating_sub(1)
                } else {
                    start
                };
                if fails(&less)? {
                    *self = less;
                }
                end = next.min(self.len(stream));
            }
            size /= 2;
        }
        Some(())
    }

    fn lower(&mut self, stream: Stream, fails: impl Fn(&Self) -> Option<bool>) -> Option<()> {
        for at in 0..self.len(stream) {
            while let Some(value) = self.0.get(&stream).and_then(|list| list.get(at).copied()) {
                let lowered = [0, value / 2, value.saturating_sub(1)].into_iter();
                let mut less = None;
                for lower in lowered.filter(|lower| *lower < value) {
                    let with = self.with(stream, |list| {
                        let lowered = list.iter().enumerate();
                        let lowered = lowered.map(|(i, each)| if i == at { lower } else { *each });
                        *list = lowered.collect();
                    });
                    if fails(&with)? {
                        less = Some(with);
                        break;
                    }
                }
                let Some(less) = less else { break };
                *self = less;
            }
        }
        Some(())
    }
}

/// Where a run's choices come from.
enum From {
    Seed(u64),
    List(Choices),
}

/// Makes a run's choices and keeps them.
pub(crate) struct Chooser {
    from: From,
    made: Choices,
    /// Each component's random state.
    states: BTreeMap<Stream, u64>,
    /// Whether every choice is now the plainest, and none is kept.
    plain: bool,
}

impl Chooser {
    fn new(from: From) -> Self {
        Self {
            from,
            made: Choices::default(),
            states: BTreeMap::new(),
            plain: false,
        }
    }

    pub(crate) fn seeded(seed: u64) -> Self {
        Self::new(From::Seed(seed))
    }

    pub(crate) fn listed(choices: &Choices) -> Self {
        Self::new(From::List(choices.clone()))
    }

    /// Makes every later choice the plainest.
    pub(crate) const fn settle(&mut self) {
        self.plain = true;
    }

    pub(crate) fn made(self) -> Choices {
        self.made.trimmed()
    }

    /// `stream`'s next choice, below `below`.
    pub(crate) fn draw(&mut self, stream: Stream, below: u32) -> u32 {
        let below = match NonZeroU32::new(below) {
            Some(below) if !self.plain && below.get() >= 2 => below,
            _ => return 0,
        };
        let made = self.made.0.entry(stream).or_default();
        let value = match &self.from {
            From::List(choices) => {
                let listed = choices.0.get(&stream).and_then(|list| list.get(made.len()));
                listed
                    .copied()
                    .unwrap_or(0)
                    .min(below.get().saturating_sub(1))
            }
            From::Seed(seed) => {
                let state = self.states.entry(stream).or_insert_with(|| {
                    // Two streams of one seed start far apart.
                    let mut numbered = STREAMS.iter().zip(1_u64..);
                    let place = numbered.find(|((each, _), _)| *each == stream);
                    mixed(seed ^ (place.map_or(0, |(_, number)| number) << 56))
                });
                *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
                u32::try_from(mixed(*state) % NonZeroU64::from(below)).unwrap_or(0)
            }
        };
        made.push(value);
        value
    }

    /// One of `of`, which is not empty, the first the plainest.
    #[expect(
        clippy::indexing_slicing,
        reason = "`draw` answers below the length it is given, and every caller passes a \
                  list of at least one, so the place is inside `of`"
    )]
    pub(crate) fn pick<T: Copy>(&mut self, stream: Stream, of: &[T]) -> T {
        let below = u32::try_from(of.len()).unwrap_or(u32::MAX);
        let place = usize::try_from(self.draw(stream, below)).unwrap_or(usize::MAX);
        of[place]
    }
}

/// `SplitMix64`'s mixing of a state into a number.
const fn mixed(state: u64) -> u64 {
    let state = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let state = (state ^ (state >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    state ^ (state >> 31)
}
