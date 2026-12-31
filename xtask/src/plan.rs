//! `cargo xtask e2e-plan`: decides how many groups GitHub's `e2e` job runs
//! the end-to-end suite in, and prints the job's matrix as JSON,
//! `{"group":[1,2,...]}`.
//! It runs on every host, since the `plan` job runs it on Linux, where
//! xtask builds neither the registry crate nor the test binary.
//!
//! The suite is the scenario files the test binary builds its tests from,
//! each neither local-only nor of an application, and the agent's session check
//! ([`SESSION_CHECK`]), the one test the binary adds outside them. Each
//! Windows group checks this reading against the test binary's own listing
//! and the real registry (`crates/verbatim-e2e-commands/src/group.rs`), so a scenario is never
//! dropped silently.
//!
//! Each scenario's estimate is its median in `xtask/e2e-durations.txt`,
//! or [`DEFAULT_SECONDS`] when the table lacks it, and the session check's is
//! [`SESSION_CHECK_SECONDS`]; a table entry naming no
//! scenario is ignored. The groups are balanced greedily, longest first,
//! each to the group with the least time so far (the lowest index on a
//! tie), with names breaking ties of time, so the assignment depends only
//! on the set of names and the table. The count is the smallest whose every
//! group's estimate is within [`TARGET_SECONDS`], which keeps the suite from
//! being the longest job of a push. A scenario estimated over the target is a
//! group of its own. The one failure is a scenario estimated over
//! [`LIMIT_SECONDS`], which the step running a group has no time for.
//!
//! With `--coverage`, for a coverage run's groups, which run an instrumented
//! build, every estimate is multiplied by
//! [`COVERAGE_SLOWDOWN`] before it is held against the target and the limit,
//! so the run gets more groups rather than longer ones. Only the count
//! changes: the split for a count is the same, so `cargo xtask e2e-group`
//! needs no flag.

use std::collections::BTreeMap;
use std::process::ExitCode;

use crate::workspace_root;

/// The checked-in table of median durations.
const DURATIONS: &str = include_str!("../e2e-durations.txt");

/// The estimate for a scenario the table lacks: longer than most
/// scenarios take, so a new one is not packed in as if it were free.
const DEFAULT_SECONDS: f64 = 60.0;

/// The most a group of several scenarios is estimated to take. Each group also
/// pays for a build and a set-up of its own, so a lower target would add
/// runners for less gain.
const TARGET_SECONDS: f64 = 160.0;

/// The most a single scenario may be estimated to take: the 11-minute timeout
/// of the step running its group, less a minute's margin and a minute for a
/// failure's evidence, such as a minidump the agent may wait a minute for.
const LIMIT_SECONDS: f64 = 540.0;

/// How much longer a scenario takes against the instrumented build of a
/// coverage run than the table says: the instrumented unit tests'
/// measured slowdown, at most 1.17, with a margin.
const COVERAGE_SLOWDOWN: f64 = 1.25;

/// The test the binary adds outside the registry: the agent's session
/// check, which is in the suite.
const SESSION_CHECK: &str = "agent_reports_an_interactive_window_station";

/// The session check's estimate: it asks the running agent one question, and
/// the table, made from the scenarios' summary, never has it.
const SESSION_CHECK_SECONDS: f64 = 1.0;

/// Runs the command with its arguments after `e2e-plan`.
pub fn run(args: &[String]) -> ExitCode {
    let slowdown = match args {
        [] => 1.0,
        [flag] if flag == "--coverage" => COVERAGE_SLOWDOWN,
        _ => {
            eprintln!("usage: cargo xtask e2e-plan [--coverage]");
            return ExitCode::from(2);
        }
    };
    let planned = table().and_then(|table| {
        let suite = read_suite()?;
        let count = group_count(&suite, &table, slowdown)?;
        Ok((suite, table, count))
    });
    let (suite, table, count) = match planned {
        Ok(planned) => planned,
        Err(error) => {
            eprintln!("e2e-plan: {error}");
            return ExitCode::FAILURE;
        }
    };
    let groups = assign(&suite, &table, count);
    let longest = groups
        .iter()
        .map(|group| total(&table, group))
        .fold(0.0, f64::max);
    eprintln!(
        "e2e-plan: {} scenarios, about {:.1} minutes by the table, in {count} groups of at most {:.1} minutes",
        suite.len(),
        total(&table, &suite) * slowdown / 60.0,
        longest * slowdown / 60.0
    );
    let indices: Vec<String> = (1..=count).map(|index| index.to_string()).collect();
    println!("{{\"group\":[{}]}}", indices.join(","));
    ExitCode::SUCCESS
}

/// The checked-in table, parsed.
///
/// # Errors
///
/// Returns the first malformed line.
pub fn table() -> Result<BTreeMap<String, f64>, String> {
    parse_durations(DURATIONS).map_err(|error| format!("xtask/e2e-durations.txt: {error}"))
}

/// The suite: the scenario files that every run has
/// ([`Scenario::in_suite`](verbatim_scenario::scenario::Scenario::in_suite)), then
/// [`SESSION_CHECK`].
///
/// # Errors
///
/// Returns an error when the scenario files cannot be read.
pub fn read_suite() -> Result<Vec<String>, String> {
    let files =
        verbatim_scenario::files::walk(workspace_root()).map_err(|problems| problems.join("\n"))?;
    let mut suite: Vec<String> = files
        .into_iter()
        .map(|found| found.scenario)
        .filter(verbatim_scenario::scenario::Scenario::in_suite)
        .map(|scenario| scenario.name)
        .collect();
    suite.push(SESSION_CHECK.to_string());
    Ok(suite)
}

/// Parses the table: `#` comments, blank lines, and lines of seconds then
/// a name.
///
/// # Errors
///
/// Returns the first line that is not seconds then a name, or that names
/// a scenario named before.
pub fn parse_durations(text: &str) -> Result<BTreeMap<String, f64>, String> {
    let mut table = BTreeMap::new();
    for (number, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut words = line.split_whitespace();
        let (Some(seconds), Some(name), None) = (words.next(), words.next(), words.next()) else {
            return Err(format!(
                "line {}: not <seconds> <name>: {line:?}",
                number + 1
            ));
        };
        let seconds: f64 = seconds
            .parse()
            .map_err(|_| format!("line {}: {seconds:?} is not a number", number + 1))?;
        if table.insert(name.to_string(), seconds).is_some() {
            return Err(format!("line {}: {name} is named twice", number + 1));
        }
    }
    Ok(table)
}

/// The table's estimate for `name`, or [`DEFAULT_SECONDS`];
/// [`SESSION_CHECK_SECONDS`] for the session check.
fn estimate(table: &BTreeMap<String, f64>, name: &str) -> f64 {
    if name == SESSION_CHECK {
        return SESSION_CHECK_SECONDS;
    }
    table.get(name).copied().unwrap_or(DEFAULT_SECONDS)
}

/// The table's estimate for some scenarios together.
#[must_use]
pub fn total(table: &BTreeMap<String, f64>, names: &[String]) -> f64 {
    names.iter().map(|name| estimate(table, name)).sum()
}

/// The number of groups: the smallest whose every group is within
/// [`TARGET_SECONDS`] or is a single scenario, each estimate multiplied by
/// `slowdown` (1 for an ordinary run).
///
/// # Errors
///
/// Returns an error naming each scenario estimated over [`LIMIT_SECONDS`],
/// since no count gives one the time.
fn group_count(
    suite: &[String],
    table: &BTreeMap<String, f64>,
    slowdown: f64,
) -> Result<usize, String> {
    let over: Vec<String> = suite
        .iter()
        .filter(|name| estimate(table, name) * slowdown > LIMIT_SECONDS)
        .map(|name| {
            format!(
                "{name} ({:.1} minutes)",
                estimate(table, name) * slowdown / 60.0
            )
        })
        .collect();
    if !over.is_empty() {
        return Err(format!(
            "{} estimated over the {:.0} minutes a group has (the step's 11-minute timeout less a minute's margin and a minute for a failure's evidence): make it faster",
            over.join(", "),
            LIMIT_SECONDS / 60.0
        ));
    }
    // It ends at one scenario to a group, if not before.
    let mut count = 1;
    while assign(suite, table, count)
        .iter()
        .any(|group| group.len() > 1 && total(table, group) * slowdown > TARGET_SECONDS)
    {
        count += 1;
    }
    Ok(count)
}

/// Splits `scenarios` into `count` groups, greedily: the longest first,
/// each to the group with the least time so far (the lowest index on a
/// tie), with names breaking ties of time. Each group is in name order.
///
/// # Panics
///
/// When `count` is 0 and there is a scenario.
#[must_use]
pub fn assign(
    scenarios: &[String],
    table: &BTreeMap<String, f64>,
    count: usize,
) -> Vec<Vec<String>> {
    let mut order: Vec<(f64, &String)> = scenarios
        .iter()
        .map(|name| (estimate(table, name), name))
        .collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    let mut groups: Vec<(f64, Vec<String>)> = vec![(0.0, Vec::new()); count];
    for (seconds, name) in order {
        let lightest = groups
            .iter_mut()
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .expect("at least one group");
        lightest.0 += seconds;
        lightest.1.push(name.clone());
    }
    groups
        .into_iter()
        .map(|(_, mut names)| {
            names.sort();
            names
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table's names and one it lacks.
    fn listing() -> Vec<String> {
        let mut names: Vec<String> = table().expect("the table parses").into_keys().collect();
        names.push("a_scenario_the_table_lacks".to_string());
        names.sort();
        names
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|name| (*name).to_string()).collect()
    }

    #[test]
    fn every_scenario_is_in_one_group_whatever_the_listing_order() {
        let table = table().expect("the table parses");
        let listed = listing();
        let mut reversed = listed.clone();
        reversed.reverse();
        for count in 1..=6 {
            let groups = assign(&listed, &table, count);
            assert_eq!(assign(&reversed, &table, count), groups, "{count} groups");
            assert_eq!(groups.len(), count);
            let mut assigned = groups.concat();
            assigned.sort();
            assert_eq!(assigned, listed, "{count} groups");
        }
    }

    #[test]
    fn a_line_that_is_no_duration_or_repeats_a_scenario_is_refused() {
        for (text, says) in [
            ("5\n", "line 1: not <seconds> <name>: \"5\""),
            ("5 a b\n", "line 1: not <seconds> <name>: \"5 a b\""),
            ("fast a\n", "line 1: \"fast\" is not a number"),
            ("# seconds\n5 a\n6 a\n", "line 3: a is named twice"),
        ] {
            assert_eq!(parse_durations(text), Err(says.to_owned()));
        }
    }

    #[test]
    fn a_scenario_the_table_lacks_counts_as_the_default_estimate() {
        let table = parse_durations("59 short\n61 long\n").expect("parses");
        // long (61) to the first group, new (60) to the second, short (59)
        // to the second as well, now the lighter.
        assert_eq!(
            assign(&names(&["long", "new", "short"]), &table, 2),
            vec![names(&["long"]), names(&["new", "short"])]
        );
    }

    #[test]
    fn the_count_is_the_fewest_groups_within_the_target() {
        // 160 seconds fill one group; 161 need two.
        let table = parse_durations("80 a\n80 b\n81 c\n").expect("parses");
        assert_eq!(group_count(&names(&["a", "b"]), &table, 1.0), Ok(1));
        assert_eq!(group_count(&names(&["a", "c"]), &table, 1.0), Ok(2));
        // 450 seconds are under three targets, but no two of these five
        // scenarios fit one group.
        let table = parse_durations("90 a\n90 b\n90 c\n90 d\n90 e\n").expect("parses");
        assert_eq!(
            group_count(&names(&["a", "b", "c", "d", "e"]), &table, 1.0),
            Ok(5)
        );
    }

    #[test]
    fn a_slowdown_multiplies_every_estimate_against_the_target() {
        // Unscaled, 160 seconds fit one group. Doubled they are 320, two to a
        // group; at 2.5 times, 100 each, no two fit.
        let table = parse_durations("40 a\n40 b\n40 c\n40 d\n").expect("parses");
        let suite = names(&["a", "b", "c", "d"]);
        assert_eq!(group_count(&suite, &table, 1.0), Ok(1));
        assert_eq!(group_count(&suite, &table, 2.0), Ok(2));
        assert_eq!(group_count(&suite, &table, 2.5), Ok(4));
    }

    #[test]
    fn a_scenario_over_the_target_is_a_group_of_its_own() {
        let table = parse_durations("540 slow\n80 a\n80 b\n").expect("parses");
        let suite = names(&["a", "b", "slow"]);
        assert_eq!(group_count(&suite, &table, 1.0), Ok(2));
        assert_eq!(
            assign(&suite, &table, 2),
            vec![names(&["slow"]), names(&["a", "b"])]
        );
        assert_eq!(group_count(&names(&["slow"]), &table, 1.0), Ok(1));
    }

    #[test]
    fn the_session_check_is_not_estimated_as_an_unknown_scenario() {
        // At the default estimate, 60 seconds, these would be over the target.
        let table = parse_durations("150 a\n").expect("parses");
        assert_eq!(
            group_count(&names(&["a", SESSION_CHECK]), &table, 1.0),
            Ok(1)
        );
    }

    #[test]
    fn a_scenario_estimated_over_the_limit_fails() {
        let table = parse_durations("541 slow\n10 quick\n").expect("parses");
        assert_eq!(
            group_count(&names(&["quick", "slow"]), &table, 1.0),
            Err("slow (9.0 minutes) estimated over the 9 minutes a group has (the step's 11-minute timeout less a minute's margin and a minute for a failure's evidence): make it faster".to_string())
        );
    }
}
