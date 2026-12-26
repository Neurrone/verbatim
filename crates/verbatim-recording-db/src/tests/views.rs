//! The three views: what each shows, how SQLite finds it, and the examples given to
//! people.

use super::*;

/// The guide's page on looking inside a recording.
const PAGE: &str = include_str!("../../../../books/dev/src/how-to/recordings.md");

/// A recording of two answered calls and one that its process's end left unanswered.
fn sealed(name: &str, pid: u32) -> (TempFolder, Connection) {
    let folder = TempFolder::new(name);
    let mut log = recorded_folder(folder.path(), pid).logs.remove(0);
    let typed = |line: &&Numbered| matches!(line.line.kind, Kind::Typed(_));
    let mut last = log.lines.iter().find(typed).unwrap().clone();
    // In place of the quit and the end.
    log.lines.truncate(log.lines.len() - 2);
    last.n = log.lines.last().unwrap().n.checked_add(1).unwrap();
    log.lines.push(last);
    let whole = verbatim_recording::finalize::Recorded {
        log,
        short: Some("it was killed".to_owned()),
    };
    let log = finalize(whole, Exit::Unknown, 1_765_300_000_000_009).log;
    let logs = Folder { logs: vec![log] };
    let path = seal_folder(folder.path(), &logs).unwrap();
    assert_eq!(load(&path).unwrap(), logs);
    let db = Connection::open(path).unwrap();
    (folder, db)
}

/// What `sql` gives, a text for each row, its columns apart by commas.
fn rows(db: &Connection, sql: &str) -> Vec<String> {
    let mut query = db.prepare(sql).unwrap_or_else(|why| panic!("{sql}: {why}"));
    let columns = query.column_count();
    let one = |row: &rusqlite::Row<'_>| {
        let values = (0..columns).map(|at| match row.get_ref(at).unwrap() {
            rusqlite::types::ValueRef::Integer(value) => value.to_string(),
            rusqlite::types::ValueRef::Text(text) => String::from_utf8_lossy(text).into_owned(),
            rusqlite::types::ValueRef::Null
            | rusqlite::types::ValueRef::Real(_)
            | rusqlite::types::ValueRef::Blob(_) => "null".to_owned(),
        });
        Ok(values.collect::<Vec<_>>().join(", "))
    };
    let rows = query.query_map([], one).unwrap();
    rows.map(Result::unwrap).collect()
}

/// `calls` gives each answered call once with its answer and how long it took, and
/// `unanswered` the others; a pass's line shows its numbers.
#[test]
fn the_views_show_calls_with_their_answers_and_those_without() {
    let (_folder, db) = sealed("recording-db-views", 18);
    let took = "SELECT process, thread, call, answer, answered - t = took, took >= 0 FROM calls";
    let calls = rows(&db, took);
    let [first, second] = calls.as_slice() else {
        panic!("{calls:?}");
    };
    assert_eq!(first, second);
    assert!(first.starts_with("core-18-1, 1, files read, {"), "{first}");
    assert!(first.ends_with(", 1, 1"), "{first}");
    let paths = rows(&db, "SELECT arguments FROM calls ORDER BY n");
    assert!(
        paths[0].contains("a.wav") && paths[1].contains("b.wav"),
        "{paths:?}"
    );
    let alone = rows(&db, "SELECT process, call, arguments FROM unanswered");
    assert_eq!(alone, [format!("core-18-1, files read, {}", paths[0])]);
    let pass = rows(
        &db,
        "SELECT pass, padding, frames, printf('%x', hash), loudest, underrun, content FROM lines WHERE kind = 'pass'",
    );
    assert_eq!(
        pass,
        [r#"3, 480, 960, fedcba9876543210, 12000, 0, [{"say":1}]"#]
    );
    let answers = rows(
        &db,
        "SELECT call FROM lines WHERE kind = 'returned' AND answers IS NOT NULL",
    );
    assert_eq!(answers, ["files read"; 2]);
}

/// What a view takes grows with the lines and not with their square: a log read once for
/// each of its lines takes minutes on a long recording.
#[test]
fn each_views_work_grows_with_the_lines() {
    let steps = |lines: i64| {
        let db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.execute_batch(&crate::schema::schema()).unwrap();
        // Calls, each with its answer, and as many lines of neither.
        db.execute_batch(&format!(
            "INSERT INTO log (id, name) VALUES (1, 'core-1-1');
            INSERT INTO kind (id, name, call) VALUES
                (1, 'call', 'files read'), (2, 'returned', NULL), (3, 'typed', NULL);
            INSERT INTO text (id, json) VALUES (1, '{{}}');
            WITH RECURSIVE at(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM at WHERE n < {lines})
            INSERT INTO line (log, n, t, kind, text, answers)
            SELECT 1, n, n, MIN((n - 1) % 4 + 1, 3), 1, IIF(n % 4 = 2, n - 1, NULL) FROM at;"
        ))
        .unwrap();
        ["lines", "calls", "unanswered"].map(|view| {
            let mut query = db.prepare(&format!("SELECT * FROM {view}")).unwrap();
            let found = query.query_map((), |_| Ok(())).unwrap().count();
            assert_eq!(found == 0, view == "unanswered");
            query.get_status(rusqlite::StatementStatus::VmStep)
        })
    };
    let (short, long) = (steps(1_000), steps(4_000));
    for (short, long) in short.into_iter().zip(long) {
        assert!(
            long < short * 6,
            "{short} steps, {long} with four times the lines"
        );
    }
}

/// SQLite finds each answer's call by its key, and reads the answers once for the calls
/// without.
#[test]
fn no_view_reads_a_log_for_every_call() {
    let (_folder, db) = sealed("recording-db-plans", 19);
    let plan = |view: &str| -> Vec<String> {
        let sql = format!("EXPLAIN QUERY PLAN SELECT * FROM {view}");
        let mut query = db.prepare(&sql).unwrap();
        let steps = query.query_map([], |row| row.get("detail")).unwrap();
        steps.map(Result::unwrap).collect()
    };
    let calls = plan("calls");
    assert_eq!(calls[0], "SCAN given", "{calls:?}");
    assert_eq!(
        calls[1], "SEARCH asked USING PRIMARY KEY (log=? AND n=?)",
        "{calls:?}"
    );
    let mut scans = calls[2..].iter().filter(|step| step.starts_with("SCAN"));
    assert_eq!(scans.next(), None, "{calls:?}");
    let unanswered = plan("unanswered");
    let mut again = unanswered.iter().filter(|step| step.contains("CORRELATED"));
    assert_eq!(again.next(), None, "{unanswered:?}");
    let lines = plan("lines");
    let mut scans = lines.iter().filter(|step| step.starts_with("SCAN"));
    assert_eq!(
        (scans.next().is_some(), scans.next()),
        (true, None),
        "{lines:?}"
    );
}

/// The examples given to people: each view's own, which SQLite keeps in the file, and
/// the page's.
pub(super) fn examples(db: &Connection) -> Vec<String> {
    let views = rows(
        db,
        "SELECT sql FROM sqlite_schema WHERE type = 'view' ORDER BY name",
    );
    assert_eq!(views.len(), 3);
    let own = views.iter().map(|sql| {
        let (_, example) = sql.split_once("-- Example: ").expect("a view's example");
        example.lines().next().unwrap().to_owned()
    });
    let page = PAGE.split("```sql\n").skip(1);
    let page = page.map(|rest| rest.split_once("```").unwrap().0.to_owned());
    let examples: Vec<_> = own.chain(page).collect();
    for view in ["lines", "calls", "unanswered"] {
        let of = |example: &&String| example.contains(&format!("FROM {view}"));
        assert!(examples.iter().filter(of).count() >= 2, "{view}");
    }
    examples
}

/// Each example runs, and those of calls find them.
#[test]
fn each_example_runs() {
    let (_folder, db) = sealed("recording-db-examples", 20);
    for example in examples(&db) {
        let found = rows(&db, &example);
        // It holds no speech.
        assert!(
            !found.is_empty() || example.contains("FROM lines"),
            "{example}"
        );
    }
}
