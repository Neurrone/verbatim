//! What a remote program read of a segment's steps, parsed once against
//! them.

use verbatim_protocol::peer::batch::Op;

use super::Raw;

/// What a remote program read of a run of a segment's steps, parsed once
/// against those steps: one read for each step from the segment's next
/// on, in order, each of its own step's kind, and none past the last step
/// the program took ([`ProgramReads::parse`]). It may answer fewer steps
/// than the program took, when the program stopped early; the rest run by
/// calls.
#[derive(Debug)]
pub(crate) struct ProgramReads<R, E> {
    pub(super) reads: Vec<Raw<R, E>>,
}

/// Why a program's reads do not parse against its steps: a defect of the
/// program's plan, for which no read is taken and the segment's steps run
/// by calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misread {
    /// The program's first step is not the segment's next.
    NotNext {
        /// The program's first step.
        first: usize,
        /// The segment's next.
        next: usize,
    },
    /// Its last step is before its first, or past the batch's end.
    NoSuchSteps {
        /// The first.
        first: usize,
        /// The last.
        last: usize,
    },
    /// More reads than steps from the first through the last.
    PastLast {
        /// How many reads.
        reads: usize,
        /// How many steps.
        steps: usize,
    },
    /// Fewer reads than steps, though the program did not stop early.
    Short {
        /// How many reads.
        reads: usize,
        /// How many steps.
        steps: usize,
    },
    /// The read at this place is not of its step's kind.
    OtherKind(usize),
}

impl<R, E> ProgramReads<R, E> {
    /// Parses `reads`, read for the steps `first` through `last` of
    /// `steps`, the segment's next being `next`; `stopped` says whether the
    /// program stopped before its last step.
    ///
    /// # Errors
    ///
    /// The first [`Misread`] found; then nothing is taken.
    pub(crate) fn parse(
        steps: &[Op],
        next: usize,
        (first, last): (usize, usize),
        reads: Vec<Raw<R, E>>,
        stopped: bool,
    ) -> Result<Self, Misread> {
        if first != next {
            return Err(Misread::NotNext { first, next });
        }
        let taken = (first <= last)
            .then(|| steps.get(first..=last))
            .flatten()
            .ok_or(Misread::NoSuchSteps { first, last })?;
        let (count, read) = (taken.len(), reads.len());
        if read > count {
            return Err(Misread::PastLast {
                reads: read,
                steps: count,
            });
        }
        if read < count && !stopped {
            return Err(Misread::Short {
                reads: read,
                steps: count,
            });
        }
        let places = (first..).zip(taken.iter().zip(&reads));
        if let Some((place, _)) = places.into_iter().find(|(_, (step, raw))| !raw.reads(step)) {
            return Err(Misread::OtherKind(place));
        }
        Ok(Self { reads })
    }
}

impl<R, E> Raw<R, E> {
    /// Whether it is what `op`'s step reads.
    fn reads(&self, op: &Op) -> bool {
        matches!(
            (op, self),
            (Op::Caret(_), Self::Caret(_))
                | (Op::ReadText(_), Self::ReadText(_))
                | (Op::ReadRange(_), Self::ReadRange { .. })
                | (Op::Select(_), Self::Select(_))
                | (Op::Visible(_), Self::Visible(_))
                | (Op::Move(_), Self::Move(_))
                | (Op::ComparePoints(_), Self::ComparePoints(_))
                | (Op::CompareSelection(_), Self::CompareSelection(_))
                | (Op::ReadTextWithFormatting(_), Self::Formatted(_))
        )
    }
}
