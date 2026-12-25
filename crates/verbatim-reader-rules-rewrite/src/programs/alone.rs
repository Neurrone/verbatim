//! A program that asks one thing of an element, for a read that joins no other
//! program: what a cache cannot hold, and calls ask in several requests.

use verbatim_model::WindowHandle;
use verbatim_windows_calls::api::Unmade;
use verbatim_windows_calls::api::program::{ProgramFailure, Shape, Shapes, StepRead};

use super::{Unread, fell_back};
use crate::platform::{Apis, Call, CallError, Classic, Platform, ReadsBy, Runs};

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
    /// What a program of `shape` alone reads of `element`, whose nearest window is
    /// `window`. None where calls read it: the listener runs no program, nor does an
    /// outpost told to run none, and a window's provider may run none.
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
        if self.runs() != Runs::Outpost(ReadsBy::Programs) {
            return Ok(None);
        }
        if self.classic(window).map_err(CallError::Missed)? == Some(Classic::Every) {
            return Ok(None);
        }
        let mut shapes = Shapes::new();
        if shapes.push(shape).is_err() {
            return Ok(None);
        }
        let failure = match self.api().run(element, &Vec::new(), &shapes) {
            Ok(Ok(answer)) => {
                return Ok(answer.steps.into_iter().next().map(|step| step.read));
            }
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
