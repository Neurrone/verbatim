//! The sealed database's tables, each declared once by its row, and its views.
//!
//! No table of distinct values carries a unique index: the writer finds each distinct
//! value by its own map, so no value is stored a second time in an index. It empties the
//! texts' map as it fills, so a text may have several rows. The lines have no index
//! beside their key: one more would add a sixth to that table and to the work at a
//! recording's end. Every time is in microseconds on the run's clock.

use std::num::{NonZeroU32, NonZeroU64};

use rusqlite::Row;
use rusqlite::types::{Assign, FromSql, FromSqlResult, ToSql, ValueRef};

use crate::table::{Column, Table, table};

/// What marks an SQLite file as a Verbatim recording: "`VbtR`", in SQLite's
/// `application_id`. No recording made before version 1 has it.
pub(crate) const APPLICATION: i64 = 0x5662_7452;

table! {
    /// The recording's one header, less its line's end.
    HeaderRow "header" (key "") {
        /// The header's line.
        json: String,
    }
}

table! {
    /// A process's log.
    LogRow "log" (id: LogKey) {
        /// Its process, as `verbatim_recording::ids::LogId` writes it.
        name: String,
    }
}

table! {
    /// What a log lacks that begins in its process's mid-run.
    LacksRow "lacks" (key "log") {
        /// The log.
        log: LogKey,
        /// The number of the first line it lacks.
        first: NonZeroU64,
        /// How many it lacks.
        count: u64,
    }
}

table! {
    /// A kind of line, or of one Windows call's lines.
    KindRow "kind" (id: KindId) {
        /// The line's kind (`verbatim_recording::line::Kind::name`).
        name: String,
        /// The Windows call, for a line of a call before it is made.
        call: Option<String>,
    }
}

table! {
    /// JSON, stored once as long as the writer holds it: a call's arguments, an
    /// answer, a release's end's `null`, an audio pass's inputs, or any other line's whole content.
    TextRow "text" (id: TextId) {
        /// It, exactly as the line held it.
        json: String,
    }
}

table! {
    /// A line of a log.
    LineRow "line" (key "log, n") {
        /// The log.
        log: LogKey,
        /// The line's number in it.
        n: NonZeroU64,
        /// The number of the thread that wrote it; none for finalizing's.
        thread: Option<NonZeroU32>,
        /// When.
        t: u64,
        /// Its kind.
        kind: KindId,
        /// The number of the call it answers, for an answer, or of the release that it
        /// ends.
        answers: Option<NonZeroU64>,
        /// Its content, as [`TextRow`] says for its kind.
        text: TextId,
    }
}

table! {
    /// What an audio pass's line holds besides its inputs.
    PassRow "pass" (key "log, n") {
        /// The line's log.
        log: LogKey,
        /// The line's number in it.
        n: NonZeroU64,
        /// The pass's number.
        pass: u64,
        /// When it ran.
        at: u64,
        /// The device's padding it read, in frames.
        padding: u64,
        /// The frames it wrote.
        frames: u64,
        /// The hash of the frames, its 64 bits as SQLite's signed integer.
        hash: i64,
        /// The loudest sample of the frames, in steps of 16-bit audio.
        loudest: u32,
        /// Whether the device had run out with sound waiting.
        underrun: bool,
    }
}

table! {
    /// A line of the video's.
    VideoRow "video" (key "place") {
        /// Its place among them, from 1.
        place: i64,
        /// The line.
        json: String,
    }
}

table! {
    /// That the video's last line was cut.
    VideoCutRow "video_cut" (key "") {
        /// The bytes left of it.
        bytes: NonZeroU64,
    }
}

table! {
    /// A line of the runner's `markers.jsonl`.
    MarkerRow "marker" (key "place") {
        /// Its place among them, from 1.
        place: i64,
        /// Its counter, placed on the lines' clock.
        t: u64,
        /// The line.
        json: String,
    }
}

table! {
    /// A file that lies beside the database.
    FileRow "file" (key "name") {
        /// Its name.
        name: String,
        /// What it is.
        kind: String,
        /// The process it is of; none for the video's.
        process: Option<String>,
        /// When it was last written.
        t: u64,
        /// Its size.
        bytes: u64,
    }
}

table! {
    /// A large value that lines name by its hash.
    BlobRow "blob" (key "") {
        /// The hash, in hexadecimal.
        hash: String,
        /// The value.
        bytes: Vec<u8>,
    }
}

/// The statements that make the tables and the views.
pub(crate) fn schema() -> String {
    [
        HeaderRow::create(),
        LogRow::create(),
        LacksRow::create(),
        KindRow::create(),
        TextRow::create(),
        LineRow::create(),
        PassRow::create(),
        VideoRow::create(),
        VideoCutRow::create(),
        MarkerRow::create(),
        FileRow::create(),
        BlobRow::create(),
        VIEWS.to_owned(),
    ]
    .concat()
}

/// Today's views as temporary ones, which an opened recording is given: SQLite finds
/// them before the file's own, which are those of the build that sealed it.
pub(crate) fn temporary_views() -> String {
    VIEWS.replace("CREATE VIEW ", "CREATE TEMPORARY VIEW ")
}

/// The views, for people; SQLite keeps each one's text, so its comment stands in the
/// file. `calls` reads the answers and finds each one's call by its key, in the order its
/// `CROSS JOIN`s state, whatever another version of SQLite would choose for plain ones.
/// `unanswered` takes the answered calls from all of them in one pass: a `NOT EXISTS`
/// would read a log for every call, and a `NOT IN` every answer for each line that is not
/// in them, looking for a null. `events` first joins what calls told of each window,
/// process id and image into the span of time it was told in, so that finding what an
/// event is of reads those few and not every call.
const VIEWS: &str = "
CREATE VIEW lines AS
-- Every line of every process, by time. An answer's line names the call it answers, in
-- answers and call, and a release's end its release, in answers. An audio pass's has its numbers in columns and its inputs as content.
-- Times are in microseconds since 1970.
-- Example: SELECT t, process, content FROM lines WHERE kind = 'speech';
SELECT
    log.name AS process,
    line.n AS n,
    line.thread AS thread,
    line.t AS t,
    kind.name AS kind,
    COALESCE(kind.call, called.call) AS call,
    text.json AS content,
    line.answers AS answers,
    pass.pass AS pass,
    pass.at AS at,
    pass.padding AS padding,
    pass.frames AS frames,
    pass.hash AS hash,
    pass.loudest AS loudest,
    pass.underrun AS underrun
FROM line
JOIN log ON log.id = line.log
JOIN kind ON kind.id = line.kind
JOIN text ON text.id = line.text
LEFT JOIN pass ON pass.log = line.log AND pass.n = line.n
LEFT JOIN line AS asked ON asked.log = line.log AND asked.n = line.answers
LEFT JOIN kind AS called ON called.id = asked.kind
ORDER BY line.t, line.log, line.n;

CREATE VIEW calls AS
-- Every Windows call that was answered: its arguments and answer, when it was made (t),
-- when its answer was written (answered) and how long that took (took), in microseconds.
-- An object's release is one too, as the call release, with the object as its argument.
-- Example: SELECT took, process, call, arguments FROM calls ORDER BY took DESC LIMIT 20;
SELECT
    log.name AS process,
    asked.n AS n,
    asked.thread AS thread,
    COALESCE(kind.call, kind.name) AS call,
    arguments.json AS arguments,
    answer.json AS answer,
    asked.t AS t,
    given.t AS answered,
    given.t - asked.t AS took
FROM line AS given
CROSS JOIN line AS asked ON asked.log = given.log AND asked.n = given.answers
CROSS JOIN log ON log.id = asked.log
CROSS JOIN kind ON kind.id = asked.kind
CROSS JOIN text AS arguments ON arguments.id = asked.text
CROSS JOIN text AS answer ON answer.id = given.text;

CREATE VIEW unanswered AS
-- Every Windows call with no answer, and every release that did not return: its process
-- ended, or the recording did, during it, or its thread unwound.
-- Example: SELECT process, thread, call, arguments FROM unanswered;
SELECT
    log.name AS process,
    line.n AS n,
    line.thread AS thread,
    line.t AS t,
    COALESCE(kind.call, kind.name) AS call,
    text.json AS arguments
FROM line
JOIN log ON log.id = line.log
JOIN kind ON kind.id = line.kind
JOIN text ON text.id = line.text
WHERE (line.log, line.n) IN (
    SELECT line.log, line.n FROM line JOIN kind ON kind.id = line.kind
    WHERE kind.call IS NOT NULL OR kind.name = 'release'
    EXCEPT SELECT log, answers FROM line WHERE answers IS NOT NULL
);

CREATE VIEW events AS
-- Every event that Windows delivered to the listener or a reader, by time: the program
-- it is of, by its process id (pid) and its file's name (program). Either is empty where
-- no call in the recording tells it. A process id, a window or a thread that was used
-- again counts as what it was told to be nearest in time.
-- Example: SELECT t, process, event FROM events WHERE program = 'explorer.exe';
WITH asked AS MATERIALIZED (
    SELECT process, call, arguments, answer, answered FROM calls
    WHERE call IN ('windows owner', 'process open', 'process image', 'uia_cache cached')
), owner AS MATERIALIZED (
    SELECT arguments ->> '$[0]' AS window, answer ->> '$.thread' AS thread,
        answer ->> '$.process' AS pid, MIN(answered) AS first, MAX(answered) AS last
    FROM asked WHERE call = 'windows owner' AND pid IS NOT NULL
    GROUP BY window, thread, pid
), cached AS MATERIALIZED (
    SELECT process, arguments ->> '$[0]' AS sender, MAX(answer ->> '$.Ok.variant.v.int') AS pid
    FROM asked WHERE call = 'uia_cache cached' AND arguments ->> '$[1]' = 30002
    GROUP BY process, sender
), image AS MATERIALIZED (
    SELECT opened.arguments ->> '$[0]' AS pid, image.answer ->> '$.Ok' AS path,
        MIN(opened.answered) AS first, MAX(image.answered) AS last
    FROM asked AS opened JOIN asked AS image
        ON image.process = opened.process AND image.arguments ->> '$[0]' = opened.answer ->> '$.Ok'
    WHERE opened.call = 'process open' AND image.call = 'process image' AND path IS NOT NULL
    GROUP BY pid, path
), delivered AS MATERIALIZED (
    SELECT process, n, t, content -> '$.callback' AS event,
        content ->> '$.callback.msaa.win_event.window' AS window,
        content ->> '$.callback.msaa.win_event.thread' AS thread,
        (SELECT value ->> '$.sender' FROM json_each(content, '$.callback.uia')) AS sender
    FROM lines WHERE kind = 'delivered'
), found AS MATERIALIZED (
    SELECT delivered.process, n, t, event, COALESCE(cached.pid, (
        SELECT pid FROM owner WHERE owner.window = delivered.window
        ORDER BY MAX(first - t, t - last, 0) LIMIT 1), (
        SELECT pid FROM owner WHERE owner.thread = delivered.thread
        ORDER BY MAX(first - t, t - last, 0) LIMIT 1)) AS pid
    FROM delivered LEFT JOIN cached
        ON cached.process = delivered.process AND cached.sender = delivered.sender
), named AS (
    SELECT *, (SELECT path FROM image WHERE image.pid = found.pid
        ORDER BY MAX(first - t, t - last, 0) LIMIT 1) AS path
    FROM found
)
SELECT process, n, t, event, pid,
    replace(path, rtrim(path, replace(path, '\\', '')), '') AS program
FROM named
ORDER BY t, process, n;
";
