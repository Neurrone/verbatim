//! The themes the page lists, and the one chosen.

use verbatim_config::themes::LoadedTheme;

/// What the theme list holds and which entry of it is selected. The theme
/// the configuration names, when it is not installed, is listed after the
/// installed themes, with the built-in default theme shown and spoken in
/// its place, as at startup. Apply keeps the configuration's choice while
/// it is selected, so only a theme the user chose replaces it (Claude,
/// 2026-11-28). The selected installed theme is held apart from the others,
/// so a selection always names a theme the list holds.
#[derive(Debug)]
pub(super) enum ThemeList {
    /// An installed theme is selected, listed after `before` and before
    /// `after`.
    Installed {
        before: Vec<LoadedTheme>,
        chosen: Box<LoadedTheme>,
        after: Vec<LoadedTheme>,
        configured: Configured,
    },
    /// The configured theme is not installed, and its entry, after these
    /// installed themes, is selected.
    Missing(Vec<LoadedTheme>),
}

/// Whether the theme the configuration names is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Configured {
    Installed,
    /// Listed after the installed themes.
    NotInstalled,
}

/// The installed themes split at the first that `is` picks, by its place
/// and the theme: those before it, it, and those after it; or all of them
/// when it picks none.
type Split = Result<(Vec<LoadedTheme>, Box<LoadedTheme>, Vec<LoadedTheme>), Vec<LoadedTheme>>;

fn split(themes: Vec<LoadedTheme>, mut is: impl FnMut(usize, &LoadedTheme) -> bool) -> Split {
    let mut before = Vec::new();
    let mut rest = themes.into_iter().enumerate();
    while let Some((at, theme)) = rest.next() {
        if is(at, &theme) {
            return Ok((
                before,
                Box::new(theme),
                rest.map(|(_, theme)| theme).collect(),
            ));
        }
        before.push(theme);
    }
    Err(before)
}

impl ThemeList {
    /// The installed `themes` with `id` selected, or, when it is not among
    /// them, the theme `configured` names.
    pub(super) fn listed(themes: Vec<LoadedTheme>, configured: &str, id: &str) -> Self {
        match split(themes, |_, loaded| loaded.theme.id == id) {
            Ok((before, chosen, after)) => {
                let installed = std::iter::once(&*chosen)
                    .chain(&before)
                    .chain(&after)
                    .any(|loaded| loaded.theme.id == configured);
                Self::Installed {
                    before,
                    chosen,
                    after,
                    configured: if installed {
                        Configured::Installed
                    } else {
                        Configured::NotInstalled
                    },
                }
            }
            Err(themes) => match split(themes, |_, loaded| loaded.theme.id == configured) {
                Ok((before, chosen, after)) => Self::Installed {
                    before,
                    chosen,
                    after,
                    configured: Configured::Installed,
                },
                Err(themes) => Self::Missing(themes),
            },
        }
    }

    /// The selected installed theme, as saved.
    pub(super) fn selected(&self) -> Option<&LoadedTheme> {
        match self {
            Self::Installed { chosen, .. } => Some(chosen.as_ref()),
            Self::Missing(_) => None,
        }
    }

    /// Whether the configured theme is installed.
    pub(super) fn configured(&self) -> Configured {
        match self {
            Self::Installed { configured, .. } => *configured,
            Self::Missing(_) => Configured::NotInstalled,
        }
    }

    /// The installed themes, in the list's order.
    pub(super) fn installed(&self) -> impl Iterator<Item = &LoadedTheme> {
        let (before, chosen, after): (&[LoadedTheme], Option<&LoadedTheme>, &[LoadedTheme]) =
            match self {
                Self::Installed {
                    before,
                    chosen,
                    after,
                    ..
                } => (before, Some(chosen.as_ref()), after),
                Self::Missing(themes) => (themes, None, &[]),
            };
        before.iter().chain(chosen).chain(after)
    }

    /// The selected entry's place in the list the page shows.
    pub(super) fn selected_index(&self) -> usize {
        match self {
            Self::Installed { before, .. } => before.len(),
            Self::Missing(themes) => themes.len(),
        }
    }

    /// Selects the entry at `index` of the list the page shows. Returns
    /// whether the selection changed: an index past the list, or the
    /// selected entry's, changes nothing.
    pub(super) fn choose(&mut self, index: usize) -> bool {
        let configured = self.configured();
        let entries = match configured {
            Configured::Installed => self.installed().count(),
            Configured::NotInstalled => self.installed().count().saturating_add(1),
        };
        if index >= entries || index == self.selected_index() {
            return false;
        }
        let themes = match std::mem::replace(self, Self::Missing(Vec::new())) {
            Self::Installed {
                mut before,
                chosen,
                after,
                ..
            } => {
                before.push(*chosen);
                before.extend(after);
                before
            }
            Self::Missing(themes) => themes,
        };
        *self = match split(themes, |at, _| at == index) {
            Ok((before, chosen, after)) => Self::Installed {
                before,
                chosen,
                after,
                configured,
            },
            // The entry after the installed themes, which is listed only
            // while the configured theme is not installed.
            Err(themes) => Self::Missing(themes),
        };
        true
    }
}
