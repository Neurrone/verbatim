//! Which calls make a batch, and what a program would have saved of it.

use crate::batches::{Batch, batches};
use crate::schema::schema;

use super::*;

/// A batch ends at the next input its thread takes, holds the outpost's calls that a
/// program can make alone, and says whether it steps down.
#[test]
fn a_batch_is_an_outposts_calls_for_one_input() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(&schema()).unwrap();
    db.execute_batch(
        r#"
        INSERT INTO log (id, name) VALUES (1, 'outpost-7-1-7'), (2, 'listener-8-1-2');
        INSERT INTO kind (id, name, call) VALUES (1, 'take', NULL), (2, 'returned', NULL),
            (3, 'typed', 'uia walk'), (4, 'typed', 'uia refill'), (5, 'typed', 'uia provider_probe');
        INSERT INTO text (id, json) VALUES (1, '{}'), (2, '["o1","o2","parent","o3"]'),
            (3, '["o1","o2","first_child","o3"]');
        INSERT INTO line (log, n, thread, t, kind, answers, text) VALUES
            (1, 1, 1, 100, 1, NULL, 1),
            (1, 2, 1, 400, 4, NULL, 1), (1, 3, 1, 1400, 2, 2, 1),
            (1, 4, 1, 1500, 3, NULL, 2), (1, 5, 2, 1600, 3, NULL, 2),
            (1, 6, 1, 2100, 2, 4, 1), (1, 7, 2, 1900, 2, 5, 1),
            (1, 8, 1, 2200, 5, NULL, 1), (1, 9, 1, 9000, 2, 8, 1),
            (1, 10, 1, 9100, 1, NULL, 1),
            (1, 11, 1, 9200, 3, NULL, 3), (1, 12, 1, 9900, 2, 11, 1),
            (2, 1, 1, 200, 3, NULL, 2), (2, 2, 1, 900, 2, 1, 1);
        "#,
    )
    .unwrap();
    let batch = |at, calls, (took, longest), what: &str, down| Batch {
        process: "outpost-7-1-7".to_owned(),
        at,
        calls,
        took,
        longest,
        what: what.to_owned(),
        down,
    };
    let mut found = batches(&db).unwrap();
    found.sort_by_key(|batch| batch.at);
    assert_eq!(
        found,
        [
            batch(300, 2, (1600, 1000), "1 refill, 1 walk parent", false),
            batch(1500, 1, (300, 300), "1 walk parent", false),
            batch(9100, 1, (700, 700), "1 walk first_child", true),
        ]
    );
    let saved: Vec<_> = found.iter().map(Batch::saved).collect();
    assert_eq!(saved, [0, 0, 0]);
    let long = |calls, took| batch(0, calls, (took, 4000), "", false).saved();
    // One call is never worth a program, however long it took.
    assert_eq!((long(1, 4000), long(9, 10_000)), (0, 2700));
}
