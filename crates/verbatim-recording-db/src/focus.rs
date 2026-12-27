//! `cargo xtask recording focus`: the focus events and foreground changes that the
//! listener told Core of in sealed recordings, by the time each reached the listener.

use std::io::Write;
use std::path::PathBuf;

use rusqlite::{Connection, Row};

use crate::read::{LoadDbError, open};

/// Every event, with what it holds. An event of Windows' own holds its window and
/// object alone, so its window's class and process are those that Verbatim was told
/// nearest to it in time, as is a process's program.
const EVENTS: &str = "
WITH told AS (
    SELECT content -> '$.item.Event.UiaFocus' AS uia, content -> '$.item.Event.WinEvent' AS win
    FROM lines WHERE process LIKE 'core%' AND kind = 'receive'
), event AS (
    SELECT uia, win, COALESCE(uia ->> '$.at', win ->> '$.at') AS at,
        COALESCE(uia ->> '$.window.window.handle', win ->> '$.ids.window') AS window
    FROM told WHERE uia IS NOT NULL OR win ->> '$.event' IN ('Focus', 'Foreground')
), asked AS MATERIALIZED (
    SELECT process, call, arguments ->> '$[0]' AS of, answer, answered FROM calls
    WHERE call IN ('windows class_name', 'windows owner', 'process open', 'process image')
), owned AS (
    SELECT *, COALESCE(uia ->> '$.window.window.process.Process', (
        SELECT answer ->> '$.process' FROM asked WHERE call = 'windows owner' AND of = window
        ORDER BY abs(answered - at) LIMIT 1)) AS pid
    FROM event
)
SELECT max(at - (SELECT MIN(t) FROM line), 0) AS after,
    COALESCE(win ->> '$.event', 'Uia') AS kind, window, pid,
    COALESCE(uia ->> '$.window.window.class.Named', (
        SELECT answer ->> '$.Ok' FROM asked WHERE call = 'windows class_name' AND of = window
        ORDER BY abs(answered - at) LIMIT 1)) AS class,
    (SELECT image.answer ->> '$.Ok' FROM asked AS opened JOIN asked AS image
        ON image.process = opened.process AND image.of = opened.answer ->> '$.Ok'
        WHERE opened.call = 'process open' AND opened.of = pid AND image.call = 'process image'
        ORDER BY abs(opened.answered - at) LIMIT 1) AS image,
    (SELECT value ->> '$.value.Ok.Text' FROM json_each(uia, '$.cached')
        WHERE value ->> '$.id' = 'Name') AS name,
    (SELECT value ->> '$.value.Ok.Role' FROM json_each(uia, '$.cached')
        WHERE value ->> '$.id' = 'Role') AS role,
    win ->> '$.ids.object' AS object, win ->> '$.ids.child' AS child
FROM owned ORDER BY at
";

/// One event, in words.
fn told(row: &Row<'_>) -> rusqlite::Result<String> {
    let text = |column| row.get::<_, Option<String>>(column);
    let number = |column| row.get::<_, Option<i64>>(column);
    let what = match &*row.get::<_, String>("kind")? {
        "Foreground" => "foreground change",
        "Focus" => "MSAA or IAccessible2 focus",
        _ => "UI Automation focus",
    };
    let mut said = format!("{} ms: {what}", row.get::<_, u64>("after")? / 1000);
    if let Some(name) = text("name")? {
        said += &format!(", {name:?}");
    }
    if let Some(role) = text("role")? {
        said += &format!(", {role}");
    }
    let image = text("image")?.unwrap_or_else(|| "a program not recorded".to_owned());
    said += &format!(", in {}", image.rsplit('\\').next().unwrap_or(&image));
    if let Some(pid) = number("pid")? {
        said += &format!(", process {pid}");
    }
    said += &format!(", window {}", row.get::<_, i64>("window")?);
    if let Some(class) = text("class")? {
        said += &format!(" of class {class}");
    }
    if let (Some(object), Some(child)) = (number("object")?, number("child")?) {
        said += &format!(", object {object}, child {child}");
    }
    Ok(said)
}

/// The events of one recording, a line each.
fn events(db: &Connection) -> rusqlite::Result<Vec<String>> {
    db.prepare(EVENTS)?.query_map([], told)?.collect()
}

/// Writes into `out` the focus events of the sealed recordings at `paths`, those of
/// each under its path.
///
/// # Errors
///
/// A database cannot be read, or `out` cannot be written.
pub fn print_focus(paths: &[PathBuf], out: &mut dyn Write) -> Result<(), LoadDbError> {
    for path in paths {
        let events = events(&open(path)?)?;
        writeln!(out, "{}: {} events", path.display(), events.len()).map_err(LoadDbError::Out)?;
        for event in events {
            writeln!(out, "{event}").map_err(LoadDbError::Out)?;
        }
    }
    Ok(())
}
