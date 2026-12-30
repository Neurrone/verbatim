//! A program that is no part of Windows, which an `application` fixture opens.

/// The program, with what it opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Application {
    /// VLC media player on a playlist: `vlc playlist=<file>,<file>`.
    Vlc(Playlist),
}

impl Application {
    pub(super) fn parse(written: &str) -> Result<Self, String> {
        written
            .strip_prefix("vlc playlist=")
            .and_then(Playlist::parse)
            .map(Self::Vlc)
            .ok_or_else(|| {
                format!("{written:?} is not vlc playlist=<file>,<file>, the one application today")
            })
    }
}

/// The file names in a playlist, at least one, none of them empty. No such file
/// need exist, since nothing plays them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Playlist(String);

impl Playlist {
    pub(super) fn parse(written: &str) -> Option<Self> {
        written
            .split(',')
            .all(|file| !file.is_empty() && !file.contains(['\\', '/', '"']))
            .then(|| Self(written.to_owned()))
    }

    /// The names, in order.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.0.split(',')
    }
}
