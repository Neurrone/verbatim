//! Small helpers for the MSAA client: building child-id `VARIANT`s.

use std::mem::ManuallyDrop;

use windows::Win32::System::Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4};

use verbatim_windows_calls::failure::{Api, Call, failure};

/// An MSAA call's result as a [`Call`], decoded once, here.
pub(crate) trait Called<T> {
    /// The answer, or why there is none, by MSAA's codes.
    fn called(self) -> Call<T>;
}

impl<T> Called<T> for windows::core::Result<T> {
    fn called(self) -> Call<T> {
        self.map_err(|error| failure(Api::Msaa, error.code().0))
    }
}

/// The `CHILDID_SELF` child identifier, addressing the object itself.
pub const CHILDID_SELF: i32 = 0;

/// Builds a `VT_I4` `VARIANT` wrapping an MSAA child id, for the `varChild`
/// argument of the `IAccessible` accessors. `VARIANT` carries no owned
/// resources for an integer, so it needs no explicit clearing.
#[must_use]
pub fn child_variant(child_id: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { lVal: child_id },
            }),
        },
    }
}

#[cfg(test)]
mod tests {
    use verbatim_windows_calls::failure::{AppFailure, CallError, FailureCode, GoneBy};
    use windows::Win32::Foundation::{E_ABORT, RPC_E_DISCONNECTED};

    use super::Called as _;

    /// An application's own `E_ABORT` is its failure, with its code; only
    /// the gate's refusal, which has none, is [`CallError::Refused`]. A
    /// disconnected object is gone, with the code that said so.
    #[test]
    fn an_applications_abort_is_its_failure() {
        let called =
            |code: windows::core::HRESULT| Err::<(), _>(windows::core::Error::from(code)).called();
        assert_eq!(
            called(E_ABORT),
            Err(CallError::Failed(AppFailure::of_code(E_ABORT.0)))
        );
        let code = FailureCode::try_from(RPC_E_DISCONNECTED.0).expect("a failure code");
        assert_eq!(
            called(RPC_E_DISCONNECTED),
            Err(CallError::Gone(GoneBy::Answer(code)))
        );
    }
}
