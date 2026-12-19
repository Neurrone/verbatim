//! The NVDA transcript add-on's client (`books/dev/src/how-to/nvda.md`), used
//! by `cargo xtask nvda capture`.
//!
//! The add-on, installed into NVDA, records each speech sequence NVDA
//! queues while a client is connected and serves the records as JSON
//! lines on 127.0.0.1, port [`PORT_BASE`] plus the Windows session id of
//! the NVDA that loaded it. [`Transcript`] is one connection, past its
//! `Hello`; [`Transcript::entries_after`] reads the entries recorded after
//! a sequence number. The add-on offers no push, so a reader polls it,
//! every [`POLL_INTERVAL`], and takes NVDA's speech as settled once it has
//! queued nothing new for a quiet period ([`QuietWait`]), the settling rule
//! of NVDA's own system tests.

use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

/// The add-on listens on this port plus its Windows session id.
pub const PORT_BASE: u16 = 44100;

/// The add-on protocol version this client speaks.
pub const PROTOCOL_VERSION: u64 = 1;

/// How often a reader polls for new entries. NVDA's own system tests poll
/// no faster than every 10 ms so as not to starve NVDA's core.
pub const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// The add-on's port for the NVDA in Windows session `session_id`.
///
/// # Errors
///
/// Returns an error if the port would be out of range.
pub fn session_port(session_id: u32) -> io::Result<u16> {
    u16::try_from(u32::from(PORT_BASE) + session_id)
        .map_err(|_| io::Error::other(format!("session id {session_id} is out of range")))
}

/// A connection to the add-on, past its `Hello`.
pub struct Transcript {
    stream: TcpStream,
    reader: BufReader<TcpStream>,
    next_id: u64,
}

impl Transcript {
    /// Connects to the add-on on `port` and says `Hello`, returning the
    /// connection and the `Hello` reply's payload, which holds
    /// `nvda_version` and `session_id`. The add-on starts recording now,
    /// and its entries' times count from now.
    ///
    /// # Errors
    ///
    /// Returns an error, saying NVDA and the add-on must be running in the
    /// agent's session, if nothing listens on `port`, or an error if the
    /// `Hello` fails.
    pub fn connect(port: u16) -> io::Result<(Self, Value)> {
        let stream = TcpStream::connect(("127.0.0.1", port)).map_err(|error| {
            io::Error::other(format!(
                "no NVDA transcript add-on on port {port} ({error}); is NVDA running in the \
                 agent's session with the add-on installed?"
            ))
        })?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let reader = BufReader::new(stream.try_clone()?);
        let mut transcript = Self {
            stream,
            reader,
            next_id: 1,
        };
        let hello =
            transcript.request(&json!({"Hello": {"protocol_version": PROTOCOL_VERSION}}))?;
        Ok((transcript, hello["Hello"].clone()))
    }

    fn request(&mut self, request: &Value) -> io::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let mut line = json!({"id": id, "request": request}).to_string();
        line.push('\n');
        self.stream.write_all(line.as_bytes())?;
        let mut reply = String::new();
        if self.reader.read_line(&mut reply)? == 0 {
            return Err(io::Error::other("the add-on closed the connection"));
        }
        let frame: Value = serde_json::from_str(&reply).map_err(io::Error::other)?;
        if let Some(message) = frame["Error"]["message"].as_str() {
            return Err(io::Error::other(format!("the add-on refused: {message}")));
        }
        Ok(frame["Reply"]["payload"].clone())
    }

    /// The entries recorded after the one numbered `seq`, oldest first.
    ///
    /// # Errors
    ///
    /// Returns an error if the request fails.
    pub fn entries_after(&mut self, seq: u64) -> io::Result<Vec<TranscriptEntry>> {
        read_reply(self.request(&json!({"Read": {"after": seq}}))?)
    }
}

/// The add-on's answer to a `Read`.
#[derive(Deserialize)]
enum ReadReply {
    /// The entries recorded after the one asked for, oldest first.
    Entries {
        /// The entries.
        entries: Vec<TranscriptEntry>,
    },
}

/// The entries of the `Read` reply's payload `payload`.
///
/// # Errors
///
/// Returns an error if the payload is not a `Read` reply whose every entry
/// has every field: a missing field is never read as empty or zero.
fn read_reply(payload: Value) -> io::Result<Vec<TranscriptEntry>> {
    let ReadReply::Entries { entries } = serde_json::from_value(payload)
        .map_err(|error| io::Error::other(format!("the add-on's Read reply: {error}")))?;
    Ok(entries)
}

/// One entry of the transcript, as the add-on sends it, `{seq, ms,
/// event}`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TranscriptEntry {
    /// Its sequence number, which a later read starts after.
    pub seq: u64,
    /// Milliseconds since the `Hello`, on the add-on's clock.
    pub ms: u64,
    /// What NVDA did.
    pub event: TranscriptEvent,
}

/// What one transcript entry records: `{"Speech": {text, priority}}`, or
/// `"Cancel"`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub enum TranscriptEvent {
    /// A speech sequence NVDA queued: its priority and its text, flattened
    /// by the add-on as NVDA's system tests flatten it.
    Speech {
        /// NVDA's speech priority, such as `normal`.
        priority: String,
        /// The flattened text.
        text: String,
    },
    /// NVDA cancelled its speech.
    Cancel,
}

/// The settling rule: speech has settled once nothing new has been
/// queued for the quiet period since the wait began or since the last
/// entry, whichever is later, and the wait gives up at its timeout.
#[derive(Clone, Copy, Debug)]
pub struct QuietWait {
    quiet: Duration,
    /// When the quiet period last started: the wait's start or its latest
    /// entry.
    last_activity: Instant,
    deadline: Instant,
}

/// Where a [`QuietWait`] stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settling {
    /// Not quiet for long enough yet.
    Waiting,
    /// Quiet for the quiet period.
    Settled,
    /// The timeout passed before it was quiet for long enough.
    TimedOut,
}

impl QuietWait {
    /// A wait beginning at `now`, settled after `quiet` with no entry, and
    /// giving up after `timeout`.
    #[must_use]
    pub fn starting_at(now: Instant, quiet: Duration, timeout: Duration) -> Self {
        Self {
            quiet,
            last_activity: now,
            deadline: now + timeout,
        }
    }

    /// Records that entries arrived at `at`, which restarts the quiet
    /// period.
    pub fn activity(&mut self, at: Instant) {
        self.last_activity = self.last_activity.max(at);
    }

    /// Where the wait stands at `now`.
    #[must_use]
    pub fn settling(&self, now: Instant) -> Settling {
        if now.saturating_duration_since(self.last_activity) >= self.quiet {
            Settling::Settled
        } else if now >= self.deadline {
            Settling::TimedOut
        } else {
            Settling::Waiting
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_add_on_s_json_reads_as_entries() {
        let entries = read_reply(json!({"Entries": {"entries": [
            {"seq": 4, "ms": 120, "event": {"Speech": {"priority": "now", "text": "a\nb"}}},
            {"seq": 5, "ms": 130, "event": "Cancel"}
        ]}}))
        .expect("entries");
        assert_eq!(
            entries,
            [
                TranscriptEntry {
                    seq: 4,
                    ms: 120,
                    event: TranscriptEvent::Speech {
                        priority: "now".to_owned(),
                        text: "a\nb".to_owned()
                    }
                },
                TranscriptEntry {
                    seq: 5,
                    ms: 130,
                    event: TranscriptEvent::Cancel
                }
            ]
        );
    }

    /// A reply missing any field is an error, never an empty, zero or
    /// repeated read.
    #[test]
    fn a_reply_missing_a_field_is_an_error() {
        let speech = json!({"Speech": {"priority": "normal", "text": "a"}});
        for payload in [
            json!({"Entries": {}}),
            json!({"Entries": {"entries": [{"ms": 1, "event": speech}]}}),
            json!({"Entries": {"entries": [{"seq": 1, "event": speech}]}}),
            json!({"Entries": {"entries": [{"seq": 1, "ms": 1, "event": {"Speech": {"priority": "normal"}}}]}}),
        ] {
            assert!(read_reply(payload.clone()).is_err(), "{payload}");
        }
    }

    #[test]
    fn the_quiet_wait_settles_after_the_quiet_period_since_the_last_activity() {
        let start = Instant::now();
        let mut wait =
            QuietWait::starting_at(start, Duration::from_secs(1), Duration::from_secs(3));
        assert_eq!(
            wait.settling(start + Duration::from_millis(999)),
            Settling::Waiting
        );
        assert_eq!(
            wait.settling(start + Duration::from_secs(1)),
            Settling::Settled
        );
        wait.activity(start + Duration::from_millis(2_500));
        assert_eq!(
            wait.settling(start + Duration::from_millis(2_900)),
            Settling::Waiting
        );
        assert_eq!(
            wait.settling(start + Duration::from_secs(3)),
            Settling::TimedOut
        );
    }
}
