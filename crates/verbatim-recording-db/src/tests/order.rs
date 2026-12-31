//! The order that the view `lines` and `recording print` give a recording's lines,
//! over every committed recording.

use std::collections::BTreeSet;
use std::path::Path;

use rusqlite::Connection;
use verbatim_scenario_replay::keep::every_committed;

/// A kept recording with today's views, whatever version it is of: what is asked of it
/// here is not its lines' form.
fn open(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(&crate::schema::temporary_views()).unwrap();
    db
}

/// By time, then log, then number, each process's lines are in its own order, and
/// each message is sent before it is received. No earlier line is then left behind
/// a later one, so this is the order that the pipes, and then the clock, give.
#[test]
fn each_recordings_lines_by_time_keep_the_order_of_their_processes_and_pipes() {
    let Some(kept) = every_committed() else {
        return;
    };
    for path in kept {
        let db = open(&path);
        let mut query = db
            .prepare("SELECT process, n, kind, content FROM lines")
            .unwrap();
        let mut rows = query.query([]).unwrap();
        let mut last = std::collections::BTreeMap::new();
        let mut received = BTreeSet::new();
        while let Some(row) = rows.next().unwrap() {
            let (log, n): (String, i64) = (row.get(0).unwrap(), row.get(1).unwrap());
            let before = last.insert(log.clone(), n).unwrap_or(0);
            assert!(before < n, "{}: log {log}, line {n}", path.display());
            let kind: String = row.get(2).unwrap();
            if kind != "send" && kind != "receive" {
                continue;
            }
            let content: String = row.get(3).unwrap();
            let content: serde_json::Value = serde_json::from_str(&content).unwrap();
            if kind == "receive" {
                received.insert(content["at"].to_string());
            } else if let Some(at) = content.get("pipe") {
                let early = received.contains(&at.to_string());
                assert!(!early, "{}: {at} is received first", path.display());
            }
        }
        assert!(!received.is_empty(), "{}", path.display());
    }
}

/// Each example of the views and of the guide's page finds something in some kept
/// recording, but for calls with no answer, which a recording that ends well may lack.
#[test]
fn each_example_finds_something_in_a_kept_recording() {
    let Some(kept) = every_committed() else {
        return;
    };
    let kept: Vec<_> = kept.iter().map(|path| open(path)).collect();
    for example in super::views::examples() {
        let finds = |db: &Connection| db.prepare(&example).unwrap().exists([]).unwrap();
        let found = kept.iter().any(finds);
        assert!(found || example.contains("unanswered"), "{example}");
    }
}
