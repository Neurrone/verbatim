//! The C interface: one call that takes a [`Call`] in JSON and answers in
//! JSON, so that a read added to the server needs nothing here (Claude,
//! 2026-12-04). Text is UTF-8 with a length, never null-terminated.
//!
//! An answer is `{"answer": <what the Rust method returns>}`, a method's
//! `Result` being `{"Ok": ...}` or `{"Err": ...}`, or `{"bad_call": <why>}`
//! for a call that is not one.

#![expect(
    unsafe_code,
    reason = "the C interface takes raw pointers and lengths from its caller"
)]

use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};

use crate::clock::{Deed, SimTime};
use crate::reads::Read;
use crate::server::Server;
use crate::world::World;

/// A call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Call {
    /// A read at `now`.
    Read(SimTime, Read),
    /// [`Server::did`].
    Did(SimTime, Deed),
    /// [`Server::next_due`].
    NextDue(SimTime),
    /// [`Server::next`].
    Next(SimTime),
    /// [`Server::finish`].
    Finish(SimTime),
    /// [`Server::misses`].
    Misses,
}

fn answer(server: &mut Server, call: &[u8]) -> serde_json::Result<Json> {
    match serde_json::from_slice(call)? {
        Call::Read(now, read) => server.read(now, read),
        Call::Did(now, deed) => serde_json::to_value(server.did(now, deed)),
        Call::NextDue(now) => serde_json::to_value(server.next_due(now)),
        Call::Next(now) => serde_json::to_value(server.next(now)),
        Call::Finish(now) => {
            server.finish(now);
            Ok(Json::Null)
        }
        Call::Misses => serde_json::to_value(server.misses()),
    }
}

/// Text the library allocated, freed with [`verbatim_world_free`].
#[repr(C)]
#[derive(Debug)]
pub struct Text {
    /// Its first byte.
    pub start: *mut u8,
    /// How many bytes it has.
    pub length: usize,
}

impl From<String> for Text {
    fn from(text: String) -> Self {
        let bytes = Box::leak(text.into_bytes().into_boxed_slice());
        Self {
            start: bytes.as_mut_ptr(),
            length: bytes.len(),
        }
    }
}

/// A server behind a lock, since a caller's threads may share it.
#[derive(Debug)]
pub struct Handle(Mutex<Server>);

/// Loads a world and starts a replay of it. `server` gets the server, or
/// null with the returned text saying why the world did not load.
///
/// # Safety
///
/// `world` is `length` readable bytes, and `server` is writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn verbatim_world_open(
    world: *const u8,
    length: usize,
    server: *mut *mut Handle,
) -> Text {
    // SAFETY: the caller's promise.
    let world = unsafe { std::slice::from_raw_parts(world, length) };
    let loaded = std::str::from_utf8(world)
        .map_err(|error| error.to_string())
        .and_then(|world| World::load(world).map_err(|error| error.to_string()));
    let (handle, error) = match loaded {
        Ok(world) => {
            let handle = Handle(Mutex::new(Server::new(world)));
            (Box::into_raw(Box::new(handle)), String::new())
        }
        Err(error) => (std::ptr::null_mut(), error),
    };
    // SAFETY: the caller's promise.
    unsafe { server.write(handle) };
    error.into()
}

/// Makes a [`Call`].
///
/// # Safety
///
/// `server` is an open one, and `call` is `length` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn verbatim_world_call(
    server: *const Handle,
    call: *const u8,
    length: usize,
) -> Text {
    // SAFETY: the caller's promise.
    let server = unsafe { &*server };
    // SAFETY: the caller's promise.
    let call = unsafe { std::slice::from_raw_parts(call, length) };
    // A panic ends the process here, so no lock is ever left poisoned.
    let mut server = server.0.lock().unwrap_or_else(PoisonError::into_inner);
    let reply = match answer(&mut server, call) {
        Ok(answer) => json!({ "answer": answer }),
        Err(error) => json!({ "bad_call": error.to_string() }),
    };
    reply.to_string().into()
}

/// Frees a text the library returned.
///
/// # Safety
///
/// `text` came from this library and was not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn verbatim_world_free(text: Text) {
    let bytes = std::ptr::slice_from_raw_parts_mut(text.start, text.length);
    // SAFETY: the caller's promise: `Text::from` leaked exactly this.
    drop(unsafe { Box::from_raw(bytes) });
}

/// Ends a replay.
///
/// # Safety
///
/// `server` is an open one, and no call on it is running or follows.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn verbatim_world_close(server: *mut Handle) {
    // SAFETY: the caller's promise: `verbatim_world_open` leaked it.
    drop(unsafe { Box::from_raw(server) });
}
