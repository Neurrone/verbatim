//! Whether something holds, as far as a table can say.

use std::collections::BTreeMap;

use verbatim_rule_types::Relative;

use super::question::{ControlNumber, Price, Question, Questions};

/// The control each path of a match found. A path inside a `not` or an
/// `any-of` finds none, since an action cannot name it.
pub(super) type Paths = BTreeMap<Vec<Relative>, ControlNumber>;

/// The answer to one part of a rule, a `T` if it holds.
#[derive(Debug)]
pub(super) enum Truth<T = Paths> {
    Yes(T),
    No,
    /// It depends on these questions.
    Open(Open),
    /// It depends on more controls than a rule may look at, or on windows past the
    /// edge of the control's program that could not be read.
    OverLimit,
}

/// The cheapest questions that something depends on.
#[derive(Debug)]
pub(super) struct Open {
    pub(super) price: Price,
    pub(super) questions: Questions,
}

impl Open {
    /// What to ask when both are open: the cheaper alone, since its answer may
    /// make the other needless.
    fn and(self, other: Self) -> Self {
        match self.price.cmp(&other.price) {
            std::cmp::Ordering::Less => self,
            std::cmp::Ordering::Greater => other,
            std::cmp::Ordering::Equal => Self {
                price: self.price,
                questions: self.questions.and(other.questions),
            },
        }
    }
}

/// What was open so far among several parts.
#[derive(Default)]
pub(super) struct OpenSoFar(Option<Open>);

impl OpenSoFar {
    pub(super) fn add(&mut self, open: Open) {
        self.0 = Some(match self.0.take() {
            Some(before) => before.and(open),
            None => open,
        });
    }

    /// That what follows the open parts holds or not only if they allow it.
    pub(super) fn or<T>(self, then: Truth<T>) -> Truth<T> {
        self.0.map_or(then, Truth::Open)
    }
}

impl<T> Truth<T> {
    pub(super) fn open(price: Price, question: Question) -> Self {
        Self::Open(Open {
            price,
            questions: Questions::one(question),
        })
    }

    /// The same, asked for no earlier than what costs this.
    pub(super) fn no_cheaper_than(self, price: Price) -> Self {
        match self {
            Self::Open(open) => Self::Open(Open {
                price: open.price.max(price),
                ..open
            }),
            Self::Yes(_) | Self::No | Self::OverLimit => self,
        }
    }

    pub(super) fn map<U>(self, change: impl FnOnce(T) -> U) -> Truth<U> {
        self.then(|found| Truth::Yes(change(found)))
    }

    pub(super) fn then<U>(self, next: impl FnOnce(T) -> Truth<U>) -> Truth<U> {
        match self {
            Self::Yes(found) => next(found),
            Self::No => Truth::No,
            Self::Open(open) => Truth::Open(open),
            Self::OverLimit => Truth::OverLimit,
        }
    }
}

impl Truth {
    pub(super) const fn of(is: bool) -> Self {
        if is {
            Self::Yes(Paths::new())
        } else {
            Self::No
        }
    }

    /// The opposite, with whatever is open still open.
    pub(super) fn not(self) -> Self {
        match self {
            Self::Yes(_) => Self::No,
            Self::No => Self::of(true),
            Self::Open(_) | Self::OverLimit => self,
        }
    }
}

/// Whether every part holds. None is looked at after one that does not.
pub(super) fn every(parts: impl Iterator<Item = Truth>) -> Truth {
    let mut found = Paths::new();
    let mut open = OpenSoFar::default();
    for part in parts {
        match part {
            Truth::Yes(paths) => found.extend(paths),
            Truth::No => return Truth::No,
            Truth::Open(more) => open.add(more),
            Truth::OverLimit => return open.or(Truth::OverLimit),
        }
    }
    open.or(Truth::Yes(found))
}

/// Whether some part holds. None is looked at after one that does.
pub(super) fn some(parts: impl Iterator<Item = Truth>) -> Truth {
    let mut open = OpenSoFar::default();
    for part in parts {
        match part {
            Truth::Yes(_) => return Truth::of(true),
            Truth::No => {}
            Truth::Open(more) => open.add(more),
            Truth::OverLimit => return open.or(Truth::OverLimit),
        }
    }
    open.or(Truth::No)
}
