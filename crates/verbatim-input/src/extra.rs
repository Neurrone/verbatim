//! What a key's `dwExtraInfo` says of who sent it: the tags Verbatim puts
//! on the keys it sends itself, read by the keyboard hook live and by the
//! replay from a key's record.

use crate::state::KeySource;

/// The `dwExtraInfo` Verbatim puts on keys it injects for its own purposes
/// (the Control tap that lets it take the foreground). The hook leaves
/// speech alone for them, as NVDA ignores the keys it injects itself; keys
/// injected on a user's behalf, such as the end-to-end harness's, carry no
/// tag and cancel speech like typed ones.
pub const OWN_INPUT_TAG: usize = 0x5642_544D;

/// The high half of the `dwExtraInfo` Verbatim puts on a key it held back
/// and now passes on to the application;
/// the low half is the key's place among the unsent keys
/// ([`Stroke::sequence`]), or 0 on the modifiers and releases sent around a
/// held key. The hook passes these keys straight down the hook chain, deciding
/// and reporting nothing, as NVDA ignores the keys its caret scripts send.
/// Keys injected on a user's behalf, such as the end-to-end harness's, carry
/// other values and are held like typed ones.
pub const PASSED_ON_TAG: usize = 0x5642_4B50 << 32;

/// The `dwExtraInfo` of the key the control plane sends for the control
/// protocol's `InjectFault { fault: PanicHook }`, on which a debug build's
/// keyboard hook panics before it decides the key, so that the key passes.
/// A release build's hook reads no such tag, since any program can send a
/// key with it.
pub const FAULT_TAG: usize = 0x5642_4654;

/// The virtual-key code of the key tagged [`FAULT_TAG`]: one Windows
/// reserves, which no keyboard sends and no application binds.
pub const FAULT_KEY: u16 = 0x07;

/// The bits of `dwExtraInfo` that hold [`PASSED_ON_TAG`].
const PASSED_ON_MASK: usize = 0xFFFF_FFFF << 32;

/// The `dwExtraInfo` of a key passed on with place `sequence` among the unsent
/// keys.
#[must_use]
pub fn passed_on_info(sequence: u32) -> usize {
    // A `usize` is 64 bits wherever the tag's shift compiles, so the
    // sequence widens losslessly into its low half.
    PASSED_ON_TAG | usize::from_ne_bytes(u64::from(sequence).to_ne_bytes())
}

/// The place among the unsent keys that a key passed on carries, when
/// `extra_info` is [`passed_on_info`]'s.
#[must_use]
pub fn passed_on_sequence(extra_info: usize) -> Option<u32> {
    if extra_info & PASSED_ON_MASK != PASSED_ON_TAG {
        return None;
    }
    // The mask leaves the low 32 bits, so the sequence always fits.
    u32::try_from(extra_info & !PASSED_ON_MASK).ok()
}

/// Who sent a key, by its event's extra information.
#[must_use]
pub fn source_of(extra_info: usize) -> KeySource {
    if extra_info == OWN_INPUT_TAG {
        KeySource::Own
    } else {
        KeySource::User
    }
}
