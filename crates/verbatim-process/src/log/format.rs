//! How an event becomes one line (`verbatim_log::Line`): its head, its
//! message, then its fields, with every control character in it escaped, so
//! that a newline in a text never makes two lines of one.

use std::fmt::{self, Write as _};

use tracing::field::{Field, Visit};
use tracing::{Event, Subscriber};
use tracing_subscriber::field::RecordFields;
use tracing_subscriber::fmt::FmtContext;
use tracing_subscriber::fmt::format::{FormatEvent, FormatFields, Writer};
use tracing_subscriber::fmt::time::{FormatTime, SystemTime};
use tracing_subscriber::registry::LookupSpan;
use verbatim_log::{Category, Head, LineKind};

use super::{ProcessName, trace_in};

/// The form of this process's lines.
pub(super) struct Form {
    /// The process, as each line names it.
    pub(super) process: ProcessName,
}

impl<S, N> FormatEvent<S, N> for Form
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        context: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut said = Said::default();
        event.record(&mut said);
        let (kind, about) = LineKind::of(event.metadata());
        let trace = trace_in(context.event_scope()).map(|trace| trace.to_string());
        let head = Head {
            time: &utc_now(),
            process: self.process.as_str(),
            kind,
            about,
            trace: trace.as_deref(),
        };
        writeln!(writer, "{head}{}{}", said.message, said.fields)
    }
}

/// What an event says, as its line has it: each part begins with the space
/// before it.
#[derive(Default)]
struct Said {
    message: String,
    fields: String,
}

impl Visit for Said {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        // Writing to a `String` never fails.
        match field.name() {
            "message" => {
                self.message.push(' ');
                let _ = write!(Escaped(&mut self.message), "{value:?}");
            }
            name => {
                let _ = write!(Escaped(&mut self.fields), " {name}={value:?}");
            }
        }
    }
}

/// Writes nothing of a span's fields, whose trace alone a line shows
/// ([`super::Traces`]).
pub(super) struct NoFields;

impl<'writer> FormatFields<'writer> for NoFields {
    fn format_fields<R: RecordFields>(&self, _: Writer<'writer>, _: R) -> fmt::Result {
        Ok(())
    }
}

/// Writes text with its control characters escaped, as `\n` for a newline.
struct Escaped<'a>(&'a mut String);

impl fmt::Write for Escaped<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for character in text.chars() {
            if character.is_control() {
                self.0.extend(character.escape_default());
            } else {
                self.0.push(character);
            }
        }
        Ok(())
    }
}

/// A line of the writer's own, with no event behind it.
pub(super) fn own_line(process: &ProcessName, kind: LineKind, message: &str) -> Vec<u8> {
    let head = Head {
        time: &utc_now(),
        process: process.as_str(),
        kind,
        about: Category::General.word(),
        trace: None,
    };
    format!("{head} {message}\n").into_bytes()
}

/// Now in UTC, to the microsecond.
pub(super) fn utc_now() -> String {
    let mut now = String::new();
    let _ = SystemTime.format_time(&mut Writer::new(&mut now));
    now
}
