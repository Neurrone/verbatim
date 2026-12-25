//! `cargo xtask recording batches`: the batches of UI Automation calls that the
//! outposts of sealed recordings made for one input each, those first that a remote
//! program would have shortened most. The estimate and what it is worth are in
//! `experiments/when-a-program-is-worth-it/readme.md`.

use std::io::Write;
use std::path::PathBuf;

use rusqlite::Connection;

use crate::read::{LoadDbError, open};

/// How many batches are written.
const MOST: usize = 10;

/// What a program costs before its first step, in microseconds.
const START: u64 = 300;

/// Every batch: an outpost's calls on one thread between two inputs it took, of those
/// a program can make. The probe of a window and the search for its element are none,
/// and the listener makes no program (its rule, not a measurement).
const BATCHES: &str = "
WITH made AS (
    SELECT line.log, line.thread, line.n, line.t, line.text, kind.call,
        SUM(kind.name = 'take') OVER (
            PARTITION BY line.log, line.thread ORDER BY line.n
        ) AS input
    FROM line JOIN kind ON kind.id = line.kind
), step AS (
    SELECT made.log, made.thread, made.input,
        CASE made.call WHEN 'uia walk' THEN 'walk ' || (text.json ->> '$[2]')
            ELSE substr(made.call, 5) END AS did,
        COUNT(*) AS calls, MIN(made.t) AS t, SUM(given.t - made.t) AS took,
        MAX(given.t - made.t) AS longest
    FROM made
    JOIN log ON log.id = made.log
    JOIN text ON text.id = made.text
    JOIN line AS given ON given.log = made.log AND given.answers = made.n
    WHERE log.name LIKE 'outpost%' AND made.call IN ('uia walk', 'uia refill', 'uia current')
    GROUP BY made.log, made.thread, made.input, did
)
SELECT log.name, MIN(step.t) - (SELECT MIN(t) FROM line), SUM(step.calls), SUM(step.took), MAX(step.longest),
    group_concat(step.calls || ' ' || step.did, ', ' ORDER BY step.did),
    MAX(step.did GLOB 'walk *' AND step.did NOT IN ('walk parent', 'walk normalize'))
FROM step JOIN log ON log.id = step.log
GROUP BY step.log, step.thread, step.input
";

/// Calls made for one input.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Batch {
    pub(crate) process: String,
    /// When its first call was made, from the recording's start.
    pub(crate) at: u64,
    pub(crate) calls: u64,
    pub(crate) took: u64,
    /// The longest of them.
    pub(crate) longest: u64,
    /// How many of each.
    pub(crate) what: String,
    /// Whether it steps down or sideways, where a program can miss a window without an
    /// error, so that it stays with calls.
    pub(crate) down: bool,
}

impl Batch {
    /// About what a program would have saved: half of the calls' time, less its start.
    /// The longest call is left out, since a program would have met one long wait too,
    /// and one call is never worth a program.
    pub(crate) fn saved(&self) -> u64 {
        let shared = self.took.saturating_sub(self.longest);
        (shared / 2).saturating_sub(START)
    }
}

/// Every batch of one recording.
pub(crate) fn batches(db: &Connection) -> Result<Vec<Batch>, LoadDbError> {
    let mut query = db.prepare(BATCHES)?;
    let rows = query.query_map([], |row| {
        Ok(Batch {
            process: row.get(0)?,
            at: row.get(1)?,
            calls: row.get(2)?,
            took: row.get(3)?,
            longest: row.get(4)?,
            what: row.get(5)?,
            down: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Milliseconds, for people.
fn ms(micros: u64) -> String {
    format!("{}.{} ms", micros / 1000, micros % 1000 / 100)
}

/// Writes into `out` the batches of the sealed recordings at `paths` that a program
/// would have shortened most, a line each.
///
/// # Errors
///
/// A database cannot be read, or `out` cannot be written.
pub fn print_batches(paths: &[PathBuf], out: &mut dyn Write) -> Result<(), LoadDbError> {
    let mut all = Vec::new();
    for path in paths {
        let found = batches(&open(path)?)?;
        all.extend(found.into_iter().map(|batch| (path, batch)));
    }
    let worth = all.iter().filter(|(_, batch)| batch.saved() > 0).count();
    let several = all.iter().filter(|(_, batch)| batch.calls > 1).count();
    let total = all.len();
    writeln!(
        out,
        "{total} batches of the outposts, {several} of more than one call, {worth} that a program might shorten; the listener's are left out, since it makes no program"
    )
    .map_err(LoadDbError::Out)?;
    all.sort_by_key(|(_, batch)| std::cmp::Reverse((batch.saved(), batch.took)));
    for (path, batch) in all.iter().take(MOST) {
        let down = if batch.down {
            "; it steps down or sideways, so it stays with calls"
        } else {
            ""
        };
        writeln!(
            out,
            "{} in {} calls, about {} saved: {}; {} at {}, {}{down}",
            ms(batch.took),
            batch.calls,
            ms(batch.saved()),
            batch.what,
            batch.process,
            ms(batch.at),
            path.display(),
        )
        .map_err(LoadDbError::Out)?;
    }
    Ok(())
}
