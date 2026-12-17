//! One client's session: its hello, its requests and what it subscribed to.

use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use crossbeam_channel::Sender;
use verbatim_log::{self as log, Category};

use super::{ConnectionEntry, ConnectionId, Registry, ServerHandlers, SpeechHistory};
use crate::protocol::{
    Frame, PROTOCOL_VERSION, ReplyPayload, Request, RequestEnvelope, read_message,
};
use crate::send_keys;

/// Runs the request-dispatch loop for one connection until the peer closes
/// it, a malformed message arrives, or the first request is not
/// [`Request::Hello`].
///
/// Registers a [`ConnectionEntry`] under `conn_id` for the duration of the
/// call (removed again before returning), so broadcasts issued concurrently
/// from other threads reach this connection while it is subscribed.
pub(super) fn run_session<R: BufRead>(
    mut reader: R,
    conn_id: ConnectionId,
    handlers: &ServerHandlers,
    (registry, history): (&Registry, &SpeechHistory),
    outbound: &Sender<Frame>,
) {
    let events_subscribed = Arc::new(AtomicBool::new(false));
    let speech_subscribed = Arc::new(AtomicBool::new(false));
    registry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(
            conn_id,
            ConnectionEntry {
                outbound: outbound.clone(),
                events_subscribed: Arc::clone(&events_subscribed),
                speech_subscribed: Arc::clone(&speech_subscribed),
            },
        );

    let mut hello_seen = false;
    loop {
        let envelope: RequestEnvelope = match read_message(&mut reader) {
            Ok(Some(envelope)) => envelope,
            Ok(None) => break,
            Err(error) => {
                log::handled!(
                    Category::Control,
                    %error, "malformed control-plane request; closing connection"
                );
                break;
            }
        };

        if !hello_seen {
            if let Request::Hello { protocol_version } = envelope.request {
                hello_seen = true;
                let negotiated = negotiate_protocol_version(protocol_version);
                let reply = Frame::Reply {
                    to: envelope.id,
                    payload: ReplyPayload::Hello {
                        protocol_version: negotiated,
                    },
                };
                if outbound.send(reply).is_err() {
                    break;
                }
                continue;
            }
            let _ = outbound.send(Frame::Error {
                to: envelope.id,
                message: "first request on a connection must be Hello".to_owned(),
            });
            break;
        }

        if matches!(envelope.request, Request::SubscribeSpeech) {
            if subscribe_speech(envelope.id, registry, history, outbound, &speech_subscribed) {
                continue;
            }
            break;
        }

        // A quit has no reply: the connection's end answers it.
        let Some(frame) =
            dispatch_request(envelope.id, envelope.request, handlers, &events_subscribed)
        else {
            continue;
        };
        if outbound.send(frame).is_err() {
            break;
        }
    }

    registry
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&conn_id);
}

/// Subscribes this connection to speech: answers request `id`, then, for
/// the first subscription, sends the speech frames broadcast before it
/// ([`SpeechHistory`]), then marks the connection subscribed. All of it
/// happens under the registry's lock, which every broadcast takes too, so
/// no frame is both in the history and sent live, and none falls between.
/// Returns whether the connection is still there.
fn subscribe_speech(
    id: u64,
    registry: &Registry,
    history: &SpeechHistory,
    outbound: &Sender<Frame>,
    speech_subscribed: &AtomicBool,
) -> bool {
    let _registry = registry.lock().unwrap_or_else(PoisonError::into_inner);
    let earlier = history
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
        .unwrap_or_default();
    let reply = Frame::Reply {
        to: id,
        payload: ReplyPayload::Ok,
    };
    // Info, not debug: when a test harness reports hearing nothing,
    // whether the subscription was ever registered is the first
    // question, and this line in the captured stderr answers it.
    log::debug!(
        Category::Control,
        replayed = earlier.len(),
        "speech subscribed on a control connection"
    );
    let sent = std::iter::once(reply)
        .chain(earlier)
        .all(|frame| outbound.try_send(frame).is_ok());
    speech_subscribed.store(true, Ordering::Relaxed);
    sent
}

/// Negotiates the protocol version for a connection: the lower of what the
/// client offers and what this build speaks. The number is all that
/// changes: the server speaks its own version's vocabulary whatever the
/// client offers. A client of version 7 is told 7, and cannot decode a frame
/// that holds a trace id, which is text from version 8 and was a number. A
/// client that sends a request a later version removed has its connection
/// closed, as for any malformed request.
pub(crate) fn negotiate_protocol_version(client_version: u32) -> u32 {
    client_version.min(PROTOCOL_VERSION)
}

/// Dispatches one already-validated (post-Hello) request to a [`Frame`]
/// reply or error, applying subscription side effects along the way; none
/// for a quit, which the connection's end answers.
fn dispatch_request(
    id: u64,
    request: Request,
    handlers: &ServerHandlers,
    events_subscribed: &AtomicBool,
) -> Option<Frame> {
    let frame = match request {
        Request::Hello { protocol_version } => Frame::Reply {
            to: id,
            payload: ReplyPayload::Hello {
                protocol_version: negotiate_protocol_version(protocol_version),
            },
        },
        Request::Status => Frame::Reply {
            to: id,
            payload: ReplyPayload::Status((handlers.status)()),
        },
        Request::SubscribeEvents => {
            events_subscribed.store(true, Ordering::Relaxed);
            Frame::Reply {
                to: id,
                payload: ReplyPayload::Ok,
            }
        }
        Request::SubscribeSpeech => Frame::Error {
            to: id,
            message: "a speech subscription is answered by its session".to_owned(),
        },
        Request::OpenMenu => match (handlers.open_menu)() {
            Ok(()) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Ok,
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::SendKeys { keys } => match send_keys::parse_all(&keys) {
            Ok(combos) => match send_keys::inject(&combos) {
                Ok(()) => Frame::Reply {
                    to: id,
                    payload: ReplyPayload::Ok,
                },
                Err(error) => Frame::Error {
                    to: id,
                    message: error.to_string(),
                },
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::Latency { last_n } => Frame::Reply {
            to: id,
            payload: ReplyPayload::Latency((handlers.latency)(last_n)),
        },
        Request::DumpTree { locations } => match (handlers.dump_tree)(locations) {
            Ok((root, truncated)) => Frame::Reply {
                to: id,
                payload: ReplyPayload::DumpTree {
                    root: crate::protocol::DumpedNode::of(root),
                    truncated,
                    locations,
                },
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::DumpRecorder => match (handlers.dump_recorder)() {
            Ok(path) => Frame::Reply {
                to: id,
                payload: ReplyPayload::DumpRecorder { path },
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::Quit => {
            (handlers.quit)();
            return None;
        }
        Request::AwaitIdle {
            after_input,
            timeout_ms,
        } => match (handlers.await_idle)(after_input, Duration::from_millis(timeout_ms)) {
            Ok(()) => Frame::Reply {
                to: id,
                payload: ReplyPayload::Idle,
            },
            Err(message) => Frame::Error { to: id, message },
        },
        Request::DumpFocus => match (handlers.dump_focus)() {
            Ok(report) => Frame::Reply {
                to: id,
                payload: ReplyPayload::FocusSnapshots(Box::new(report)),
            },
            Err(message) => Frame::Error { to: id, message },
        },
    };
    Some(frame)
}
