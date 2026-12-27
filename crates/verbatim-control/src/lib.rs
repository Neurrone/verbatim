//! Control plane.
//!
//! One protocol fronting Core for dev tooling and, later, remote support:
//! event and speech streams, key injection, status, latency timelines and
//! dumps. [`protocol`] is its vocabulary, [`plane`] serves it from Core's
//! process, [`client`] is the client every tool shares, and [`send_keys`]
//! presses the keys a client asks for.
//!
//! The only transport is a named pipe whose security descriptor, open to
//! the owning interactive user alone and labelled at the user's ordinary
//! (Medium) integrity level with no read up and no write up, so a
//! Low-integrity or app container process cannot open it while an ordinary
//! client reaches a Core that runs higher, is the sole access control; remote SMB clients
//! are rejected, and the protocol itself carries
//! no authentication. A Verbatim inside a VM is reached by a client running
//! inside that VM, or through the test agent's control tunnel.
//!
//! Tier: Windows-specific. The plane's one thread, `verbatim-control-plane`, owns the pipe's instances and every connection; Core's thread only posts to it, which takes no lock and waits on nothing, and the plane reads nothing of another thread's to answer. Start reading at `plane.rs`, and at `verbatim-control-protocol` for the messages.
//!
//! [`protocol`] is that crate, given here whole: a crate that uses the pipe names the messages as `verbatim_control::protocol`, and one that does not, as Core and its shell's logic, names `verbatim-control-protocol` itself, so that it depends on nothing Windows-specific.
//!
//! - The plane makes the next pipe instance before it reads a connection, so a client opening its next connection on an answer never finds every instance busy.
//! - A connection's requests are taken one at a time: while one is out to Core, its next line waits in its bytes and other connections go on.
//! - A request handed to Core carries a `Responder` whose answer, or whose drop unanswered, posts the one reply back; a client reads `ABANDONED` for a drop.
//! - A `Client` is single-threaded, so its synchronous pipe handle never has a read and a write at once; only a TCP client may `split` into a sender and a receiver for two threads.
//! - `Hello` must name `PROTOCOL_VERSION`, and a connection that does not say it first is answered an error and closed.
//! - `InjectFault`'s answers are on `protocol::Request::InjectFault`; where the plane sends each fault is a pure function of the build kind and Core's hook (`plane/faults.rs`).

// Unit tests may panic, index, cast and compute freely.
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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

pub mod client;
pub mod plane;
pub mod send_keys;

pub use verbatim_control_protocol as protocol;
