//! Which of Windows' failure codes say a call's subject has gone, by the
//! API that answered (ADR 0005, "Calls that reach another application"): Windows'
//! meaning of its codes, which the readers' rules read.

/// `UIA_E_ELEMENTNOTAVAILABLE`.
pub const UIA_E_ELEMENTNOTAVAILABLE: i32 = 0x8004_0201_u32.cast_signed();
/// `RPC_E_DISCONNECTED`.
pub const RPC_E_DISCONNECTED: i32 = 0x8001_0108_u32.cast_signed();
/// `RPC_E_CALL_CANCELED`: the call was given up by whoever made it, which says
/// nothing of its subject.
pub const RPC_E_CALL_CANCELED: i32 = 0x8001_0002_u32.cast_signed();
/// `CO_E_OBJNOTCONNECTED`.
pub const CO_E_OBJNOTCONNECTED: i32 = 0x8004_01FD_u32.cast_signed();
/// `RPC_E_SERVER_DIED`.
pub const RPC_E_SERVER_DIED: i32 = 0x8001_0007_u32.cast_signed();
/// `RPC_E_SERVER_DIED_DNE`.
pub const RPC_E_SERVER_DIED_DNE: i32 = 0x8001_0012_u32.cast_signed();
/// `RPC_S_SERVER_UNAVAILABLE`, as an `HRESULT`: what a call answers once
/// the provider's process has exited.
pub const RPC_S_SERVER_UNAVAILABLE: i32 = 0x8007_06BA_u32.cast_signed();
/// `RPC_S_CALL_FAILED`, as an `HRESULT`.
pub const RPC_S_CALL_FAILED: i32 = 0x8007_06BE_u32.cast_signed();
/// `RPC_S_CALL_FAILED_DNE`, as an `HRESULT`.
pub const RPC_S_CALL_FAILED_DNE: i32 = 0x8007_06BF_u32.cast_signed();

/// Whether a failed UI Automation call's `code` says the element itself is
/// gone: UI Automation reports it no longer available, or the provider's
/// process or proxy has disconnected or become unreachable. Any other
/// failure, a timeout from a busy provider above all, says nothing about
/// whether the element is still alive.
#[must_use]
pub fn uia_gone(code: i32) -> bool {
    [
        UIA_E_ELEMENTNOTAVAILABLE,
        RPC_E_DISCONNECTED,
        CO_E_OBJNOTCONNECTED,
        RPC_E_SERVER_DIED,
        RPC_E_SERVER_DIED_DNE,
        RPC_S_SERVER_UNAVAILABLE,
        RPC_S_CALL_FAILED,
        RPC_S_CALL_FAILED_DNE,
    ]
    .contains(&code)
}

/// Whether a failed MSAA call's `code` says the object's process or the
/// object itself has gone. MSAA's `RPC_S_SERVER_UNAVAILABLE` is a failure
/// and not gone (ADR 0005, "Calls that reach another application").
#[must_use]
pub fn msaa_gone(code: i32) -> bool {
    [
        RPC_E_DISCONNECTED,
        CO_E_OBJNOTCONNECTED,
        RPC_E_SERVER_DIED,
        RPC_E_SERVER_DIED_DNE,
    ]
    .contains(&code)
}
