//! Which of its two ways the run's cells of this column are checked.

use super::marshalled;

/// Says it in the run's output, which `.config/nextest.toml` shows for this test
/// though it passes: every other case of the column passes either way.
#[test]
#[ignore = "the real-API matrix: run under the desktop rules, after `cargo build -p mockapp`"]
fn the_run_says_which_way_its_objects_are_read() {
    marshalled();
}
