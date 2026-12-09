//! Control plane (decision D8; `books/dev/src/explanation/architecture.md`, "Standing rules without a number").
//!
//! One protocol fronting Core for dev tooling and, later, remote support:
//! event and speech streams, gesture and key injection, status, latency
//! timelines, lifecycle. The only transport is a named
//! pipe whose owner-only security descriptor, restricting it to the owning
//! interactive user, is the sole access control; remote SMB clients are
//! rejected, and the protocol itself carries no authentication. A Verbatim
//! inside a VM is reached by a client running inside that VM, or through
//! the test agent's control tunnel. Remote support, with its own
//! transport, is not implemented. The E2E harness and `verbatim-inspect`
//! are the first clients (D8).
//!
//! Milestone M1 pulled a minimal protocol v0 forward from M2 so every M1
//! change is verifiable live: [`protocol`] holds the vocabulary,
//! [`server`] the named-pipe server, and [`client`] the client.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it
// (`docs/design/lints-and-unsafe.md`, section 5).
#![allow(unsafe_code)]

pub mod client;
pub mod plane;
pub mod protocol;
pub mod send_keys;
pub mod server;
