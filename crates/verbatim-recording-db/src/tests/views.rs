//! The three views: what each shows, how SQLite finds it, and the examples given to
//! people.

use verbatim_recording::ids::{ObjectId, RefId};
use verbatim_recording::line::{Copied, Release, Released, Returned};

use super::*;

/// The guide's page on looking inside a recording.
const PAGE: &str = include_str!("../../../../books/dev/src/how-to/recordings.md");

/// A recording of two steps, with two answered calls and one that its process's end
/// left unanswered. Before that one stand lines of the kinds `more`, as many as are
/// given.
fn sealed(name: &str, pid: u32, more: Vec<Kind>) -> (TempFolder, Connection) {
    let folder = TempFolder::new(name);
    let mut log = recorded_folder(folder.path(), pid).logs.remove(0);
    let typed = |line: &&Numbered| matches!(line.line.kind, Kind::Typed(_));
    let last = log.lines.iter().find(typed).unwrap().clone();
    // In place of the quit and the end.
    log.lines.truncate(log.lines.len() - 2);
    for kind in more.into_iter().map(Some).chain([None]) {
        let mut line = last.clone();
        line.n = log.lines.last().unwrap().n.checked_add(1).unwrap();
        line.line.t += line.n.get();
        line.line.kind = kind.unwrap_or(line.line.kind);
        log.lines.push(line);
    }
    let whole = verbatim_recording::finalize::Recorded {
        log,
        short: Some("it was killed".to_owned()),
    };
    let log = finalize(whole, Exit::Unknown, 1_765_300_000_000_009).log;
    let logs = Folder { logs: vec![log] };
    mark(folder.path(), &[marker(1, 0), marker(2, 2)]);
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
    let (_folder, db) = sealed("recording-db-views", 18, Vec::new());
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

/// A release is among the calls with how long it took, and one its process's end cut
/// off among the others.
#[test]
fn the_views_show_a_release_as_a_call() {
    let object: ObjectId = "o1.1".parse().unwrap();
    let copied: RefId = "r1.2".parse().unwrap();
    let first = RefId::first(object);
    let (_folder, db) = sealed("recording-db-releases", 19, Vec::new());
    let last = rows(
        &db,
        "SELECT MAX(n) FROM lines WHERE process = 'core-19-1' AND kind = 'typed'",
    );
    let next: u64 = last[0].parse().unwrap();
    let line = |after: u64| NonZeroU64::new(next + after).unwrap();
    let release = |reference| Kind::Release(Release { reference, object });
    let more = vec![
        Kind::Typed(serde_json::from_str(r#"["process open",1]"#).unwrap()),
        Kind::Returned(Returned {
            call: line(0),
            answer: Json::parse(br#"{"Ok":"o1.1"}"#).unwrap(),
        }),
        Kind::Copy(Copied {
            reference: copied,
            object,
        }),
        release(first),
        Kind::Released(Released(line(3))),
        release(copied),
    ];
    let (_folder, db) = sealed("recording-db-releases-more", 19, more);
    let took = "SELECT n, arguments, answer, took > 0 AND answered - t = took FROM calls WHERE call = 'release'";
    let argument = |reference: &str| format!(r#"{{"reference":"{reference}","object":"o1.1"}}"#);
    let expected = format!("{}, {}, null, 1", line(3), argument("r1.1"));
    assert_eq!(rows(&db, took), [expected]);
    let cut = "SELECT n, arguments FROM unanswered WHERE call = 'release'";
    let expected = format!("{}, {}", line(5), argument("r1.2"));
    assert_eq!(rows(&db, cut), [expected]);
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
                (1, 'typed', 'files read'), (2, 'returned', NULL), (3, 'clock', NULL);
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
    let (_folder, db) = sealed("recording-db-examples", 20, Vec::new());
    for example in examples(&db) {
        let found = rows(&db, &example);
        // It holds no speech.
        assert!(
            !found.is_empty() || example.contains("FROM lines"),
            "{example}"
        );
    }
}
