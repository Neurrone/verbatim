//! The copy of VLC media player that an `application vlc` fixture opens
//! ([`crate::scenario_file`]), with settings of the run's own.

use std::io;

use verbatim_scenario::scenario::Playlist;

use crate::portable::Release;
use crate::scenario::{Launch, ScenarioRun, Start};

/// The pinned release, whose SHA-256 is the one `VideoLAN` lists beside it.
/// `VideoLAN` has no ARM64 archive of VLC 3, so Windows 11 on ARM runs this one by
/// emulation.
pub const RELEASE: Release = Release {
    name: "VLC media player",
    version: "3.0.24",
    prefix: "vlc",
    executable: "vlc.exe",
    // VLC keeps its settings in a folder named `portable` beside it.
    marker: r"portable\vlcrc",
    url: |version| {
        format!(
            "https://downloads.videolan.org/pub/videolan/vlc/{version}/win64/vlc-{version}-win64.zip"
        )
    },
    sha256: "fcf30850371ad10c9373cc4f0f4501e7dee49e3e9ae9f20c72fb2661a1ca6323",
};

/// Its window's title while nothing plays.
pub(crate) const TITLE: &str = "VLC media player";

/// Opens VLC on `playlist` with its default settings and brings its window
/// forward. Its window closes at cleanup, and it must exit then.
///
/// # Errors
///
/// Returns an error if VLC cannot be started, or its window does not open or
/// take the foreground.
pub(crate) fn open(scenario: &mut ScenarioRun, playlist: &Playlist) -> io::Result<()> {
    let folder = format!(r"{}\{}", scenario.run_directory(), RELEASE.folder());
    scenario.delete_agent_folder(&format!(r"{folder}\portable"))?;
    scenario.write_agent_file(&format!(r"{folder}\{}", RELEASE.marker), b"")?;
    let mut arguments: Vec<String> = [
        // Another VLC, a person's own, is never handed the playlist.
        "--no-one-instance",
        // No first-run question, nothing from the network.
        "--no-qt-privacy-ask",
        "--no-metadata-network-access",
        "--no-qt-updates-notif",
        // Nothing plays, and no sound device is needed.
        "--no-playlist-autostart",
        "--aout=adummy",
        "--no-qt-system-tray",
    ]
    .map(str::to_owned)
    .to_vec();
    arguments.extend(playlist.files().map(|file| format!(r"{folder}\{file}")));
    let launch = Launch {
        start: Start::AsItOpens,
        owns_window: true,
        ..Launch::titled(TITLE)
    };
    scenario.launch(
        &format!(r"{folder}\{}", RELEASE.executable),
        &arguments,
        launch,
    )?;
    Ok(())
}
