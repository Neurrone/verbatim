//! The sealed database's tables, indexes and view.
//!
//! A distinct table carries no unique index: the writer finds each
//! distinct value by its own map, so no value is stored a second time in
//! an index; it empties the map as it fills, so a value may have several rows. A `line` row's `thread` is null for a line the finalizing
//! wrote, which no thread did; its `body` is null for a call, whose
//! content is its `call` row's shape, and for an answer, which its call's
//! row holds. A `lacks` row is of a log that begins in its process's mid-run:
//! how many lines come before it, after the process's first, and the number of
//! the first of them. A `marker` row is a line of the runner's `markers.jsonl`, its
//! `t` the line's counter placed on the lines' own scale. A `file` row is a
//! file that lies beside the database: its
//! `process` names the log of the process it is of and is null for the
//! video's files, and its `t` is on the lines' own scale.

/// The schema, run once on a new database.
pub(crate) const SCHEMA: &str = "
CREATE TABLE header (json TEXT NOT NULL);
CREATE TABLE log (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE lacks (
    log INTEGER PRIMARY KEY REFERENCES log (id),
    first INTEGER NOT NULL,
    count INTEGER NOT NULL
);
CREATE TABLE kind (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE shape (
    id INTEGER PRIMARY KEY,
    kind INTEGER NOT NULL REFERENCES kind (id),
    args TEXT NOT NULL
);
CREATE TABLE answer (id INTEGER PRIMARY KEY, json TEXT NOT NULL);
CREATE TABLE body (id INTEGER PRIMARY KEY, json TEXT NOT NULL);
CREATE TABLE line (
    log INTEGER NOT NULL REFERENCES log (id),
    n INTEGER NOT NULL,
    thread INTEGER,
    t INTEGER NOT NULL,
    kind INTEGER NOT NULL REFERENCES kind (id),
    body INTEGER REFERENCES body (id),
    inputs INTEGER REFERENCES body (id)
);
CREATE TABLE call (
    log INTEGER NOT NULL REFERENCES log (id),
    n INTEGER NOT NULL,
    shape INTEGER NOT NULL REFERENCES shape (id),
    answer_n INTEGER,
    answer INTEGER REFERENCES answer (id)
);
CREATE TABLE video (place INTEGER PRIMARY KEY, json TEXT NOT NULL);
CREATE TABLE video_cut (bytes INTEGER NOT NULL);
CREATE TABLE marker (
    place INTEGER PRIMARY KEY,
    t INTEGER NOT NULL,
    json TEXT NOT NULL
);
CREATE TABLE file (
    name TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    process TEXT,
    t INTEGER NOT NULL,
    bytes INTEGER NOT NULL
);
CREATE TABLE blob (hash TEXT NOT NULL, bytes BLOB NOT NULL);
";

/// The indexes the reader's and the view's queries need, made after the
/// rows are written, which is faster than keeping them while writing.
pub(crate) const INDEXES: &str = "
CREATE INDEX line_by_log ON line (log, n);
CREATE INDEX call_by_log ON call (log, n);
CREATE INDEX call_by_answer ON call (log, answer_n);
";

/// The view `lines`: each line whole, by time, a line of an earlier log first where two are equal. A call's row
/// holds its kind, its arguments and its answer; an answer's row names the
/// call it answers.
pub(crate) const VIEW: &str = "
CREATE VIEW lines AS
SELECT
    log.name AS process,
    line.n AS n,
    line.thread AS thread,
    line.t AS t,
    kind.name AS kind,
    called.name AS call,
    COALESCE(shape.args, body.json) AS content,
    inputs.json AS inputs,
    answer.json AS answer,
    answered.n AS answers
FROM line
JOIN log ON log.id = line.log
JOIN kind ON kind.id = line.kind
LEFT JOIN body ON body.id = line.body
LEFT JOIN body AS inputs ON inputs.id = line.inputs
LEFT JOIN call ON call.log = line.log AND call.n = line.n
LEFT JOIN shape ON shape.id = call.shape
LEFT JOIN kind AS called ON called.id = shape.kind
LEFT JOIN answer ON answer.id = call.answer
LEFT JOIN call AS answered ON answered.log = line.log AND answered.answer_n = line.n
ORDER BY line.t, line.log, line.n;
";
