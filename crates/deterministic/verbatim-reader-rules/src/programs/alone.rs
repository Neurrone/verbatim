//! The programs that join no step's: one that asks one thing of an element, which a
//! cache cannot hold and calls ask in several requests, and one that reads headers.

use verbatim_model::WindowHandle;
use verbatim_windows_calls::api::program::{Header, ProgramFailure, Shape, Shapes, StepRead};
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::{Gated, Unmade};

use super::table::HEADERS_AT_ONCE;
use super::{Unread, fell_back};
use crate::platform::{Apis, Call, CallError, Classic, Platform, ReadsBy, Runs, Tally};

/// The programs that a window whose provider fails one with `failure` runs no
/// more, `formatted` one that reads a text's controls and formatting.
pub(super) const fn classic(failure: ProgramFailure, formatted: bool) -> Option<Classic> {
    match failure {
        ProgramFailure::Unsupported(_) if formatted => Some(Classic::Formatted),
        ProgramFailure::Import(_)
        | ProgramFailure::Unsupported(_)
        | ProgramFailure::Unavailable(_) => Some(Classic::Every),
        ProgramFailure::Execute(_)
        | ProgramFailure::Uia(_)
        | ProgramFailure::ResultType { .. }
        | ProgramFailure::MissingResult(_)
        | ProgramFailure::Failed { .. } => None,
    }
}

impl<A: Apis> Platform<A> {
    /// What a program of `shape` alone reads of `element`, as [`Self::alone`].
    ///
    /// # Errors
    ///
    /// A refusal, or a replay's miss.
    pub(crate) fn ask_alone(
        &mut self,
        element: &A::Element,
        window: WindowHandle,
        shape: Shape,
    ) -> Call<Option<StepRead<A::Range, A::Element>>> {
        let mut shapes = Shapes::new();
        if shapes.push(shape).is_err() {
            return Ok(None);
        }
        let answer = self.alone(window, |api| api.run(element, &Vec::new(), &shapes))?;
        let step = answer.and_then(|answer| answer.steps.into_iter().next());
        Ok(step.map(|step| step.read))
    }

    /// What programs read of `headers`, all of `window`, each with `properties`
    /// cached and its text: none for one that calls read, as in [`Self::alone`],
    /// or that a program could not read.
    ///
    /// # Errors
    ///
    /// A refusal, or a replay's miss.
    pub(crate) fn headers(
        &mut self,
        headers: &[A::Element],
        window: WindowHandle,
        properties: &Vec<UiaPropertyId>,
    ) -> Call<Vec<Header<A::Element>>> {
        let mut all = Vec::new();
        for part in headers.chunks(HEADERS_AT_ONCE) {
            let read = self.alone(window, |api| api.headers(&part.to_vec(), properties))?;
            let mut read = read.unwrap_or_default();
            read.resize_with(part.len(), || None);
            all.extend(read);
        }
        Ok(all)
    }

    /// What the program that `run` runs answers, of elements whose nearest window is
    /// `window`. None where calls read it: the listener runs no program, nor does an
    /// outpost told to run none, and a window's provider may run none.
    ///
    /// # Errors
    ///
    /// A refusal, or a replay's miss.
    fn alone<T>(
        &mut self,
        window: WindowHandle,
        run: impl FnOnce(&mut Gated<A, Tally>) -> Result<Result<T, ProgramFailure>, Unmade<A::Miss>>,
    ) -> Call<Option<T>> {
        if self.runs() != Runs::Outpost(ReadsBy::Programs) {
            return Ok(None);
        }
        if self.classic(window).map_err(CallError::Missed)? == Some(Classic::Every) {
            return Ok(None);
        }
        let failure = match run(self.api()) {
            Ok(Ok(answer)) => return Ok(Some(answer)),
            Ok(Err(failure)) => failure,
            Err(Unmade::Refused) => return Err(CallError::Refused),
            Err(Unmade::Missed(miss)) => return Err(CallError::Missed(miss.into())),
        };
        if let Some(classic) = classic(failure, false) {
            self.keep_classic(window, classic)
                .map_err(CallError::Missed)?;
        }
        fell_back(window, Unread::Failed(failure));
        Ok(None)
    }
}
