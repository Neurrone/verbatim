//! The views: what each shows, how SQLite finds it, and the examples given to
//! people.

use verbatim_recording::ids::{ObjectId, RefId};
use verbatim_recording::line::{Copied, Release, Released, Returned};
use verbatim_scenario_replay::keep::committed;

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
    let logs = ended(log, Some("it was killed"), Exit::Unknown);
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

/// An event is of the program that owns its window, or its thread where the window was
/// never asked about, or of its element's cached process id. A process id that a second
/// program had later is each one's at its time, and an event that no call tells of has
/// neither.
#[test]
fn an_event_is_of_the_program_that_had_its_process_id_then() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(&crate::schema::schema()).unwrap();
    db.execute_batch("INSERT INTO log (id, name) VALUES (1, 'listener-1-1');")
        .unwrap();
    let mut n = 0;
    let mut line = |t: i64, kind: &str, call: Option<&str>, json: &str, answers: Option<i64>| {
        n += 1;
        let kind = db
            .query_row(
                "INSERT INTO kind (name, call) VALUES (?1, ?2) RETURNING id",
                (kind, call),
                |row| row.get::<_, i64>(0),
            )
            .unwrap();
        db.execute("INSERT INTO text (id, json) VALUES (?1, ?2)", (n, json))
            .unwrap();
        db.execute(
            "INSERT INTO line (log, n, t, kind, text, answers) VALUES (1, ?1, ?2, ?3, ?1, ?4)",
            (n, t, kind, answers),
        )
        .unwrap();
        n
    };
    let mut answered = |t: i64, call: &str, arguments: &str, answer: &str| {
        let asked = line(t, "typed", Some(call), arguments, None);
        line(t, "returned", None, answer, Some(asked));
    };
    for (t, object, path) in [
        (100, "o1.1", r"\\A\\first.exe"),
        (900, "o1.2", r"\\A\\second.exe"),
    ] {
        answered(t, "process open", "[7]", &format!(r#"{{"Ok":"{object}"}}"#));
        let object = format!(r#"["{object}"]"#);
        answered(
            t,
            "process image",
            &object,
            &format!(r#"{{"Ok":"{path}"}}"#),
        );
        answered(t, "windows owner", "[50]", r#"{"thread":60,"process":7}"#);
    }
    // One that ended before its image was read.
    answered(500, "process open", "[8]", r#"{"Ok":"o1.3"}"#);
    answered(500, "process image", r#"["o1.3"]"#, r#"{"Err":5}"#);
    let cached = r#"{"Ok":{"variant":{"vt":3,"v":{"int":8}}}}"#;
    answered(500, "uia_cache cached", r#"["o2.1",30002,false]"#, cached);
    let mut event = |t: i64, callback: &str| {
        line(
            t,
            "delivered",
            None,
            &format!(r#"{{"callback":{callback}}}"#),
            None,
        );
    };
    let window = |window: i64, thread: i64| {
        format!(r#"{{"msaa":{{"win_event":{{"window":{window},"thread":{thread}}}}}}}"#)
    };
    event(200, &window(50, 60));
    event(300, r#"{"uia":{"focus":{"sender":"o2.1"}}}"#);
    event(800, &window(51, 60));
    event(850, &window(51, 61));
    let events = rows(&db, "SELECT t, pid, program FROM events");
    assert_eq!(
        events,
        [
            "200, 7, first.exe",
            "300, 8, null",
            "800, 7, second.exe",
            "850, null, null"
        ]
    );
}

/// The view finds the program in a recording of today's product, by the names that its calls
/// and messages are written with: a name that changed in them alone would leave it finding
/// nothing, which no example of its own makes tell. A UI Automation event is found by its
/// element, and a window's by the window's owner, or by its thread where no call asked for
/// that.
#[test]
fn a_committed_recordings_events_have_their_program() {
    let Some(recording) = committed("editable_text/scenarios/text_box_keys") else {
        return;
    };
    let db = crate::read::open(&recording).unwrap();
    let found = |which: &str| {
        let sql = format!(
            "SELECT COUNT(*) > 0 FROM events WHERE program = 'text_box_form.exe' AND {which}"
        );
        assert_eq!(rows(&db, &sql), ["1"], "{which}");
    };
    const WINDOW: &str = "event ->> '$.msaa.win_event.window'";
    const ASKED: &str = "(SELECT arguments ->> '$[0]' FROM calls WHERE call = 'windows owner')";
    found("event ->> '$.uia.focus.sender' IS NOT NULL");
    found(&format!("{WINDOW} IN {ASKED}"));
    found(&format!("{WINDOW} NOT IN {ASKED}"));
}

/// What a view takes grows with the lines and not with their square: a log read once for
/// each of its lines takes minutes on a long recording.
#[test]
fn each_views_work_grows_with_the_lines() {
    let steps = |lines: i64| {
        let db = Connection::open_in_memory().unwrap();
        db.pragma_update(None, "foreign_keys", false).unwrap();
        db.execute_batch(&crate::schema::schema()).unwrap();
        // Calls, each of another window with its answer, and as many lines of neither, of
        // which half are the windows' events.
        db.execute_batch(&format!(
            "INSERT INTO log (id, name) VALUES (1, 'core-1-1');
            INSERT INTO kind (id, name, call) VALUES
                (1, 'typed', 'windows owner'), (2, 'returned', NULL), (3, 'clock', NULL),
                (4, 'delivered', NULL);
            WITH RECURSIVE at(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM at WHERE n < {lines})
            INSERT INTO text (id, json) SELECT n, CASE n % 4
                WHEN 1 THEN json_array((n + 3) / 4)
                WHEN 2 THEN json_object('thread', n / 4, 'process', n / 4)
                ELSE json_object('callback', json_object('msaa', json_object('win_event',
                    json_object('window', n / 4, 'thread', 0)))) END FROM at;
            WITH RECURSIVE at(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM at WHERE n < {lines})
            INSERT INTO line (log, n, t, kind, text, answers)
            SELECT 1, n, n, (n - 1) % 4 + 1, n, IIF(n % 4 = 2, n - 1, NULL) FROM at;"
        ))
        .unwrap();
        ["lines", "calls", "unanswered", "events"].map(|view| {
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

/// A recording is asked by today's views, whichever it was sealed with: one from before a
/// view was corrected, or was there at all, answers as one sealed now.
#[test]
fn an_opened_recording_has_todays_views() {
    let (_folder, db) = sealed("recording-db-todays-views", 21, Vec::new());
    let path = PathBuf::from(db.path().unwrap());
    let lines = "SELECT process, n, kind, content FROM lines";
    let now = rows(&db, lines);
    db.execute_batch(
        "DROP VIEW events; DROP VIEW lines;
        CREATE VIEW lines AS SELECT name AS process, 1 AS n, 'then' AS kind, 2 AS content FROM log;",
    )
    .unwrap();
    assert_ne!(rows(&db, lines), now);
    drop(db);
    let db = crate::read::open(&path).unwrap();
    assert_eq!(rows(&db, lines), now);
    crate::events::print_events_by_program(&path, &mut Vec::new()).unwrap();
}

/// The examples given to people: each of today's views' own, which stands in its text,
/// and the page's, which has one of each view at least.
pub(super) fn examples() -> Vec<String> {
    let schema = crate::schema::schema();
    let views: Vec<_> = (schema.split("CREATE VIEW ").skip(1))
        .map(|view| view.split_once(" AS\n").expect("a view's name"))
        .collect();
    assert_ne!(views.len(), 0);
    let own = views.iter().map(|(_, view)| {
        let (_, example) = view.split_once("-- Example: ").expect("a view's example");
        example.lines().next().unwrap().to_owned()
    });
    let page = PAGE.split("```sql\n").skip(1);
    let page = page.map(|rest| rest.split_once("```").unwrap().0.to_owned());
    let examples: Vec<_> = own.chain(page).collect();
    for (view, _) in views {
        let of = |example: &&String| example.contains(&format!("FROM {view}"));
        assert!(examples.iter().filter(of).count() >= 2, "{view}");
    }
    examples
}

/// Each example runs, and those of calls find them.
#[test]
fn each_example_runs() {
    let (_folder, db) = sealed("recording-db-examples", 20, Vec::new());
    for example in examples() {
        let found = rows(&db, &example);
        // It holds no speech and no event.
        let none = ["FROM lines", "FROM events"];
        assert!(
            !found.is_empty() || none.iter().any(|of| example.contains(of)),
            "{example}"
        );
    }
}
