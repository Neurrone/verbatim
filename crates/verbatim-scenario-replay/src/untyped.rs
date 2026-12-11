//! The answers to the calls still recorded as untyped `call` lines, with a
//! kind and raw arguments: a reader's hook filter (`docs/design/recording.md`,
//! section 5.1). Each is parsed here as the live raw half writes it.
// TODO(replay): this goes as the hook's filter moves behind the API traits
// (the amendment's "Callbacks"), whose calls `World::typed` answers.

use std::cell::RefCell;
use std::rc::Rc;

use verbatim_raw::api::Missed;
use verbatim_raw::raw::Raw;
use verbatim_reader_rules_rewrite::win_event::FilterReads;

use crate::world::World;

/// Windows' raw reads answered from the recording's untyped lines, as the
/// live raw half records them: a reader's hook filter's.
///
/// A miss, which the world lists and which fails the scenario, is passed
/// up as [`Missed`], and the composing layer answers it, as `Platform`
/// answers a typed miss (`docs/design/recording.md`, "The replay build's
/// amendment").
#[derive(Clone, Debug)]
pub struct ReplayRaw {
    world: Rc<RefCell<World>>,
}

impl ReplayRaw {
    /// The raw reads over `world`.
    #[must_use]
    pub const fn new(world: Rc<RefCell<World>>) -> Self {
        Self { world }
    }

    /// Whether the hook numbered `hook` is the install's hook scoped to
    /// csrss's process, as the hook's callback read it.
    ///
    /// # Errors
    ///
    /// [`Missed`], listed.
    pub fn desktop_name_hook(&self, hook: i64) -> Result<bool, Missed> {
        self.read("is desktop name hook", &[Raw::Int(hook)], bool_of)
    }

    /// The answer to `kind` with `args`, parsed by `parse`.
    ///
    /// # Errors
    ///
    /// [`Missed`] for a miss or an answer of another shape, which is
    /// listed.
    fn read<T>(
        &self,
        kind: &str,
        args: &[Raw],
        parse: impl FnOnce(&Raw) -> Option<T>,
    ) -> Result<T, Missed> {
        let raw = self.world.borrow_mut().answer(kind, args).ok_or(Missed)?;
        parse(&raw).ok_or_else(|| {
            self.world.borrow_mut().unparsed(kind, &raw);
            Missed
        })
    }
}

/// A recorded integer that fits `T`.
fn int_of<T: TryFrom<i64>>(raw: &Raw) -> Option<T> {
    match raw {
        Raw::Int(value) => T::try_from(*value).ok(),
        Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded boolean.
const fn bool_of(raw: &Raw) -> Option<bool> {
    match raw {
        Raw::Bool(value) => Some(*value),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// A recorded string, lossily, as the live platform's string is Rust's.
fn text_of(raw: &Raw) -> Option<String> {
    match raw {
        Raw::Str(text) => Some(text.lossy()),
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized
        | Raw::List(_) => None,
    }
}

/// The hook's filter's reads over the replay's untyped lines, keeping the
/// first miss. The filter takes no miss of its own, so a read after a miss
/// answers nothing found, and [`FilterLines::kept`] drops the filter's
/// answer: an event filtered over a miss is never delivered.
#[derive(Debug)]
pub struct FilterLines {
    raw: ReplayRaw,
    missed: Result<(), Missed>,
}

impl FilterLines {
    /// The filter's reads over `raw`.
    #[must_use]
    pub const fn new(raw: ReplayRaw) -> Self {
        Self {
            raw,
            missed: Ok(()),
        }
    }

    /// The filter's answer, `kept`, made over these reads.
    ///
    /// # Errors
    ///
    /// [`Missed`] when a read missed, which the world listed.
    pub fn kept<T>(self, kept: T) -> Result<T, Missed> {
        self.missed.map(|()| kept)
    }

    /// What `read` found, or `nothing` after keeping its miss.
    fn or_nothing<T>(&mut self, read: Result<T, Missed>, nothing: T) -> T {
        read.unwrap_or_else(|miss| {
            self.missed = Err(miss);
            nothing
        })
    }
}

impl FilterReads for FilterLines {
    fn desktop(&mut self) -> isize {
        let read = self.raw.read("desktop window", &[], int_of);
        self.or_nothing(read, 0)
    }

    fn foreground(&mut self) -> isize {
        let read = self.raw.read("foreground window", &[], int_of);
        self.or_nothing(read, 0)
    }

    fn class(&mut self, window: isize) -> String {
        let read = self
            .raw
            .read("window class", &[Raw::handle(window)], text_of);
        self.or_nothing(read, String::new())
    }
}
