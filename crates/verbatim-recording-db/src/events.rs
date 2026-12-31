//! How many events each program gave a recording, which says whether a run was of the
//! programs its scenario is about.

use std::io::Write;
use std::path::Path;

use crate::read::{LoadDbError, open};

/// The events by program, most first.
const BY_PROGRAM: &str = "
SELECT program, COUNT(*) AS events FROM events
GROUP BY program ORDER BY events DESC, program
";

/// Writes into `out` how many events of each program the sealed recording at `path`
/// holds, a line each, most first.
///
/// # Errors
///
/// The database cannot be read, or `out` cannot be written.
pub fn print_events_by_program(path: &Path, out: &mut dyn Write) -> Result<(), LoadDbError> {
    let db = open(path)?;
    let mut query = db.prepare(BY_PROGRAM)?;
    let rows = query.query_map([], |row| {
        Ok((row.get::<_, Option<String>>(0)?, row.get::<_, u64>(1)?))
    })?;
    writeln!(out, "its events by program:").map_err(LoadDbError::Out)?;
    for row in rows {
        let (program, events) = row?;
        let program = program.as_deref().unwrap_or("a program not recorded");
        writeln!(out, "- {program}: {events}").map_err(LoadDbError::Out)?;
    }
    Ok(())
}
