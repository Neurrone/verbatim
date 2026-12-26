//! What a load refuses: each fact of the tables broken in turn, and a file of another
//! kind or version.

use verbatim_recording::line::VERSION;

use super::*;

/// Seals a recording of the Core `pid`, and gives a way to break it: the refusal of a
/// load after `sql`, run on the recording as it was sealed.
fn breaks(name: &str, pid: u32) -> (TempFolder, impl Fn(&str) -> String) {
    let folder = TempFolder::new(name);
    let logs = recorded_folder(folder.path(), pid);
    let path = seal_folder(folder.path(), &logs).unwrap();
    let pristine = std::fs::read(&path).unwrap();
    assert!(load(&path).is_ok());
    let broken = move |sql: &str| {
        std::fs::write(&path, &pristine).unwrap();
        let db = Connection::open(&path).unwrap();
        // SQLite would refuse an id that names no row.
        db.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        db.execute_batch(sql).unwrap();
        drop(db);
        load(&path).expect_err(sql).to_string()
    };
    (folder, broken)
}

/// Each row that names another that is not there, or is not what its table's rows are, a
/// line gone and a line renumbered are refused, by the row's name.
#[test]
fn a_broken_row_fails_the_load() {
    let (folder, broken) = breaks("recording-db-broken", 4);
    let line = |kind: &str| format!("WHERE kind IN (SELECT id FROM kind WHERE name = '{kind}')");
    let cases = [
        // Ids that name no row.
        (
            "UPDATE line SET kind = 99 WHERE n = 1".to_owned(),
            "line, row core-4-1 1: its kind 99 is not there",
        ),
        (
            "UPDATE line SET text = 999 WHERE n = 2".to_owned(),
            "line, row core-4-1 2: its text 999 is not there",
        ),
        (
            "DELETE FROM text WHERE id = 1".to_owned(),
            "line, row core-4-1 1: its text 1 is not there",
        ),
        (
            "UPDATE line SET log = 7 WHERE n = 5".to_owned(),
            "line, row core-4-1 6: the loader numbers it 5",
        ),
        ("UPDATE line SET log = 7".to_owned(), "core-4-1, line 1: "),
        (
            "INSERT INTO line SELECT 7, n, thread, t, kind, answers, text FROM line".to_owned(),
            "line, row log 7: there is no line or no log of its own",
        ),
        (
            "INSERT INTO lacks VALUES (7, 3, 1)".to_owned(),
            "lacks, row log 7: ",
        ),
        // Lines gone or renumbered.
        (
            "DELETE FROM line WHERE n = 6".to_owned(),
            "line, row core-4-1 7: the loader numbers it 6",
        ),
        (
            "DELETE FROM line WHERE n = 1".to_owned(),
            "line, row core-4-1 2: the loader numbers it 1",
        ),
        (
            "UPDATE line SET n = n + 100 WHERE n = (SELECT MAX(n) FROM line)".to_owned(),
            "the loader numbers it ",
        ),
        // Kinds, and what their lines hold.
        (
            "UPDATE kind SET name = 'gossip' WHERE name = 'clock'".to_owned(),
            "\"gossip\" is no kind",
        ),
        (
            "UPDATE kind SET call = NULL".to_owned(),
            "a typed line's row holds what its kind does not",
        ),
        (
            "UPDATE kind SET call = 'files read' WHERE name = 'clock'".to_owned(),
            "a clock line's row holds what its kind does not",
        ),
        (
            format!("UPDATE line SET answers = NULL {}", line("returned")),
            "a returned line's row holds what its kind does not",
        ),
        (
            format!("UPDATE line SET answers = 3 {}", line("clock")),
            "a clock line's row holds what its kind does not",
        ),
        (
            format!("UPDATE line SET answers = 2 {}", line("returned")),
            "an answer to line 2",
        ),
        (
            format!(
                "UPDATE text SET json = '{{}}' WHERE id IN (SELECT text FROM line {})",
                line("typed")
            ),
            "a call's arguments are no array",
        ),
        (
            format!(
                "UPDATE text SET json = 'no' WHERE id IN (SELECT text FROM line {})",
                line("clock")
            ),
            "expected ident",
        ),
        (
            "DELETE FROM pass".to_owned(),
            "it has no row in the table pass",
        ),
        (
            "INSERT INTO pass SELECT log, 1, pass, at, padding, frames, hash, loudest, underrun FROM pass"
                .to_owned(),
            "pass, row log 1: there is no line",
        ),
        // Values that are none of their columns'.
        (
            "UPDATE line SET thread = 0 WHERE n = 3".to_owned(),
            "line, row log 1, n 3: Integer 0 out of range at index 2",
        ),
        (
            "UPDATE line SET t = -5 WHERE n = 3".to_owned(),
            "line, row log 1, n 3: Integer -5 out of range at index 3",
        ),
        // The rest of the tables.
        (
            "UPDATE blob SET bytes = X'00'".to_owned(),
            "does not hold whole",
        ),
        (
            "UPDATE blob SET hash = 'not-a-hash'".to_owned(),
            "blob, row not-a-hash: the name is no hash",
        ),
        (
            "UPDATE log SET name = 'nobody-1'".to_owned(),
            "log, row nobody-1: ",
        ),
        (
            "INSERT INTO header SELECT json FROM header".to_owned(),
            "header, row all: 2 rows, not one",
        ),
    ];
    for (sql, why) in cases {
        let refused = broken(&sql);
        assert!(refused.contains(why), "{sql}: {refused}");
    }
    assert!(matches!(
        load(&folder.path().join("missing.sqlite")),
        Err(LoadDbError::Database(_))
    ));
}

/// A file that does not say it is a recording, or says it is one of another version, is
/// refused before any of its tables is read, whatever asks.
#[test]
fn a_file_of_another_kind_or_version_is_refused() {
    let (folder, broken) = breaks("recording-db-version", 17);
    let foreign = "not a Verbatim recording, or one made before version 1";
    let next = VERSION + 1;
    let other = format!("a recording of version {next}; this build reads version {VERSION}");
    let another = format!("PRAGMA user_version = {next}");
    let old = format!("a recording of version 0; this build reads version {VERSION}");
    for (sql, why) in [
        ("PRAGMA application_id = 0", foreign),
        (
            "PRAGMA application_id = 0; PRAGMA user_version = 29",
            foreign,
        ),
        (&another, &other),
        ("PRAGMA user_version = 0; DROP TABLE line", &old),
    ] {
        assert_eq!(broken(sql), why, "{sql}");
        let path = folder.path().join(DATABASE);
        assert_eq!(files(&path).unwrap_err().to_string(), why);
        assert_eq!(crate::markers(&path).unwrap_err().to_string(), why);
        let printed = crate::read::print_lines(&path, &mut Vec::new());
        assert_eq!(printed.unwrap_err().to_string(), why);
    }
}

/// Every table is `STRICT`, so that no value is stored as another type than its
/// column's.
#[test]
fn every_table_holds_its_columns_types() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(&crate::schema::schema()).unwrap();
    let mut query = db
        .prepare("SELECT name, strict FROM pragma_table_list WHERE type = 'table' AND name NOT LIKE 'sqlite%'")
        .unwrap();
    let tables = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)));
    let tables: Vec<(String, bool)> = tables.unwrap().map(Result::unwrap).collect();
    assert_eq!(tables.len(), 12, "{tables:?}");
    assert!(tables.iter().all(|(_, strict)| *strict), "{tables:?}");
}
