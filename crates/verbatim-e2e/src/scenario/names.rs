//! The names the harness gives the documents, folders and windows it makes,
//! and whether a name is one of them.

use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Text in the title of every window the harness opens on purpose: the
/// document a [`Document`] names is named with it, so
/// its window can be told from the user's own windows of the same
/// application and found by title (a Notepad harness tab closed as a tab),
/// as NVDA's system tests name their Notepad documents.
pub const DOCUMENT_MARKER: &str = verbatim_scenario::scenario::MARKER;

/// The text naming a harness document, folder, or window `name` in this
/// run: the shared [`DOCUMENT_MARKER`], `name`, and a token unique to this
/// run of the test binary. A document of a fixed name would let an
/// application restore state saved by an earlier run, as Windows 11 Notepad
/// restores a file's last selection, which a failed run can leave anywhere;
/// a new name has none. A window titled with it is found by that title,
/// and closed by that title by the next launch's sweep when nothing else
/// identifies it ([`sweep_leftovers`](super::starting::sweep_leftovers)).
#[must_use]
pub fn harness_marker(name: &str) -> String {
    marked(name, run_token())
}

fn marked(name: &str, token: &str) -> String {
    format!("{DOCUMENT_MARKER}{name}-{token}")
}

/// The token unique to this run of the test binary that every
/// [`harness_marker`] ends with.
#[must_use]
pub fn run_token() -> &'static str {
    static TOKEN: OnceLock<String> = OnceLock::new();
    TOKEN.get_or_init(|| token_of(since_epoch()))
}

fn since_epoch() -> Duration {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default()
}

/// The token of a run whose first name is made at `at`, since the Unix
/// epoch: the milliseconds in base 36, so a harness document's name stays
/// short.
fn token_of(at: Duration) -> String {
    let mut value = at.as_millis();
    let mut digits = Vec::new();
    loop {
        let digit = u8::try_from(value % 36).unwrap_or(0);
        digits.push(char::from_digit(u32::from(digit), 36).unwrap_or('0'));
        value /= 36;
        if value == 0 {
            break;
        }
    }
    digits.iter().rev().collect()
}

/// 15 July 2026, the day the harness was first built: no run's token is of a
/// time before it.
const FIRST_RUN: Duration = Duration::from_hours(24 * 20_649);

/// Whether `text` is, whole, a name [`harness_marker`] makes, in this run or
/// an earlier one, and so no name a person gives a file of theirs that only
/// starts as one does.
pub(super) fn is_harness_name(text: &str) -> bool {
    is_made_by(text, run_token(), since_epoch())
}

/// Whether a window titled `title` is one the harness named, File Explorer's
/// for a folder of its and an elevated console among them: the console host
/// puts "Administrator: " before the title, and a shell that titles its tab
/// shows "settling" after it first
/// ([`ScenarioRun::launch`](super::ScenarioRun::launch)).
pub(super) fn is_harness_window(title: &str) -> bool {
    let shown = title.strip_prefix("Administrator: ").unwrap_or(title);
    let named = shown.split_once(" - ").map_or(shown, |(name, _)| name);
    is_harness_name(named.strip_suffix(" settling").unwrap_or(named))
}

/// Whether `text` is a name the run of the token `own` makes, whatever the
/// clock has been set to since, or one a run no later than `latest` made: a
/// scenario's name, with a fixture's after it or not, between the marker and
/// the token of a time the harness can have run at. A word of eight letters
/// reads as a token too, but of another time.
fn is_made_by(text: &str, own: &str, latest: Duration) -> bool {
    let parts = text.strip_prefix(DOCUMENT_MARKER);
    let Some((name, token)) = parts.and_then(|rest| rest.rsplit_once('-')) else {
        return false;
    };
    let named = !name.is_empty()
        && name.chars().all(|letter| {
            letter.is_ascii_lowercase() || letter.is_ascii_digit() || matches!(letter, '_' | '-')
        });
    let at = u64::from_str_radix(token, 36).map(Duration::from_millis);
    let earlier = at.is_ok_and(|at| (FIRST_RUN..=latest).contains(&at) && token == token_of(at));
    named && (token == own || earlier)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 16 December 2026, 09:52 UTC, and the token of a run then.
    const THEN: Duration = Duration::from_millis(1_797_414_743_627);
    const TOKEN: &str = "mxpybwaz";

    #[test]
    fn a_name_the_harness_makes_is_its_own() {
        assert_eq!(token_of(THEN), TOKEN);
        for name in ["notepad_keys", "review_word-text-box"] {
            assert!(is_made_by(&marked(name, TOKEN), "later", THEN), "{name}");
            assert!(is_harness_name(&harness_marker(name)), "{name}");
        }
    }

    /// A person's file can start as a harness document does.
    #[test]
    fn a_name_that_only_starts_as_the_harnesss_is_not_its_own() {
        for name in [
            "verbatim-e2e-notes",
            "verbatim-e2e-my-document",
            "verbatim-e2e-my-settings",
            "verbatim-e2e-",
            "verbatim-e2e--mxpybwaz",
            "verbatim-e2e-mxpybwaz",
            "verbatim-e2e-notes-mxpybwaz (1)",
            "verbatim-e2e-My notes-mxpybwaz",
            "verbatim-e2e-notes-MXPYBWAZ",
            "verbatim-e2e-notes-0mxpybwaz",
            "copy of verbatim-e2e-notes-mxpybwaz",
        ] {
            assert!(!is_made_by(name, "another", THEN), "{name}");
        }
        assert!(!is_made_by("verbatim-e2e-notes-mxpybwb0", TOKEN, THEN));
    }

    /// The clock can be set back after a run made its token.
    #[test]
    fn a_runs_own_name_is_its_own_whatever_the_clock_says() {
        let name = marked("notes", TOKEN);
        for now in [Duration::ZERO, FIRST_RUN] {
            assert!(is_made_by(&name, TOKEN, now), "{now:?}");
            assert!(!is_made_by(&name, "another", now), "{now:?}");
        }
    }

    #[test]
    fn a_window_is_the_harnesss_by_the_name_its_title_holds() {
        let name = harness_marker("terminal_output-windows-terminal");
        for title in [
            name.clone(),
            format!("{name} - File Explorer"),
            format!("Administrator: {name}"),
            format!("Administrator: {name} settling"),
        ] {
            assert!(is_harness_window(&title), "{title}");
        }
        for title in ["verbatim-e2e-notes - File Explorer", "Administrator: notes"] {
            assert!(!is_harness_window(title), "{title}");
        }
    }
}
