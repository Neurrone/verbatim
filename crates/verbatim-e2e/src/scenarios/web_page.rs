//! A web page in Microsoft Edge, which the harness starts with a profile of
//! its own: another profile's Edge is another process, so the windows,
//! session and settings of the user's own Edge are never touched.

use std::io;

use crate::scenario::{Launch, ScenarioRun, Start, harness_marker};

/// Where every Windows 11 has Edge, on ARM64 as on x64. Its installer adds it
/// to no search path.
const EDGE: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";

/// The harness folder of the page and the profile, whose name is short
/// because Edge nests a profile's files deep, and a path has 260 characters.
const FOLDER: &str = "web";

/// The profile's settings before its first start: the address bar suggests
/// nothing, neither from a search engine nor from what Edge finds on the
/// machine, which would be the names of its user's own files.
const SETTINGS: &str = r#"{"search":{"suggest_enabled":false},"localsuggest":{"enabled":false}}"#;

/// Opens `page`, a page's HTML, in Edge and brings its window forward, titled
/// with [`harness_marker`] of `name`, once the page has loaded ([`marked`]).
/// The window closes at cleanup, its Edge exits then, and the folder with the
/// page and the profile is deleted.
///
/// # Errors
///
/// Returns an error if the page cannot be written, Edge cannot be started, or
/// its window does not open with the page loaded or take the foreground.
pub(crate) fn open(scenario: &mut ScenarioRun, name: &str, page: &str) -> io::Result<()> {
    let title = harness_marker(name);
    let folder = scenario.harness_folder(FOLDER);
    // Until the page has a title, the window has its file's name, which must
    // not hold the marker.
    let file = format!(r"{folder}\page.html");
    scenario.write_agent_file(&file, marked(page, &title).as_bytes())?;
    let settings = format!(r"{folder}\profile\Default\Preferences");
    scenario.write_agent_file(&settings, SETTINGS.as_bytes())?;
    let launch = Launch {
        // Opened minimized and then brought forward, Edge 159 left the focus
        // on its window, and nothing in the page had it.
        start: Start::AsItOpens,
        owns_window: true,
        ..Launch::titled(&title)
    };
    scenario.launch(EDGE, &arguments(&folder, &file), launch)?;
    Ok(())
}

/// `page` with a script that titles it `title` once it and all it holds have
/// loaded, so that the window's title is the evidence of that. The script
/// comes last, so the page's own content is as its author wrote it.
fn marked(page: &str, title: &str) -> String {
    format!(
        "{page}\n<script>addEventListener('load', () => {{ document.title = {title:?}; }});</script>\n"
    )
}

/// What Edge is started with to show `file` alone, its profile in `folder`.
fn arguments(folder: &str, file: &str) -> Vec<String> {
    [
        &format!(r"--user-data-dir={folder}\profile"),
        // No first-run pages, and no question about the default browser.
        "--no-first-run",
        "--no-default-browser-check",
        // An elevated Edge otherwise starts another that is not, outside the
        // job that ends what the harness started, and exits.
        "--do-not-de-elevate",
        // A new profile otherwise signs in with the Windows account.
        "--disable-features=msImplicitSignin",
        "--disable-sync",
        "--disable-extensions",
        // Everything but the page's file goes through a proxy that is not
        // there, so nothing waits for the network or comes from it. Edge shows
        // a bar about a switch that maps host names, but not about this one.
        "--disable-background-networking",
        "--disable-component-update",
        "--proxy-server=127.0.0.1:9",
        "--new-window",
        file,
    ]
    .map(str::to_owned)
    .to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title comes with the page's load and never before it, or a page
    /// still loading would be taken for a loaded one.
    #[test]
    fn a_page_takes_the_windows_title_only_as_it_loads() {
        let page = "<!doctype html><title>Loading</title><p>a";
        let marked = marked(page, "verbatim-e2e-x");
        let script = marked.strip_prefix(page).expect("the page comes first");
        assert_eq!(
            script.trim(),
            "<script>addEventListener('load', () => { document.title = \"verbatim-e2e-x\"; });</script>"
        );
    }

    /// The page is the one thing opened, in a profile that is not the user's.
    #[test]
    fn edge_opens_the_page_alone_in_a_profile_of_the_runs() {
        let arguments = arguments(r"C:\run\web", r"C:\run\web\page.html");
        assert_eq!(arguments[0], r"--user-data-dir=C:\run\web\profile");
        let opened: Vec<_> = arguments
            .iter()
            .filter(|argument| !argument.starts_with("--"))
            .collect();
        assert_eq!(opened, [r"C:\run\web\page.html"]);
    }
}
