//! The order that the view `lines` and `recording print` give a recording's lines,
//! over every committed recording.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::DATABASE;

/// The database of each committed recording.
fn kept() -> Vec<PathBuf> {
    let features =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../verbatim-core-rewrite/src/features");
    let entries = |folder: &Path| -> Vec<PathBuf> {
        let entries = std::fs::read_dir(folder).into_iter().flatten();
        entries.map(|entry| entry.unwrap().path()).collect()
    };
    let scenarios = entries(&features);
    let scenarios = scenarios
        .iter()
        .flat_map(|feature| entries(&feature.join("scenarios")));
    let databases = scenarios.map(|scenario| scenario.join(DATABASE));
    databases.filter(|database| database.exists()).collect()
}

/// By time, then log, then number, each process's lines are in its own order, and
/// each message is sent before it is received. No earlier line is then left behind
/// a later one, so this is the order that the pipes, and then the clock, give.
#[test]
fn each_recordings_lines_by_time_keep_the_order_of_their_processes_and_pipes() {
    let kept = kept();
    assert_ne!(kept, [""; 0].map(PathBuf::from));
    for path in kept {
        let db = Connection::open(&path).unwrap();
        let mut query = db
            .prepare(
                "SELECT line.log, line.n, kind.name, body.json FROM line \
                 JOIN kind ON kind.id = line.kind LEFT JOIN body ON body.id = line.body \
                 ORDER BY line.t, line.log, line.n",
            )
            .unwrap();
        let mut rows = query.query([]).unwrap();
        let mut last = std::collections::BTreeMap::new();
        let mut received = BTreeSet::new();
        while let Some(row) = rows.next().unwrap() {
            let (log, n): (i64, i64) = (row.get(0).unwrap(), row.get(1).unwrap());
            let before = last.insert(log, n).unwrap_or(0);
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
