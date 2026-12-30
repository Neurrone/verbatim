//! The built-in modules' folder as Core's shell read it, and what it came to:
//! `extensions/builtin` beside the program, each folder there with a
//! `module.toml` a module, named as its folder is.
//!
//! What came from the disk is what is written of it; the live read and the
//! replay's decoding both parse that, by [`Listed::parsed`], so nothing parsed is
//! recorded beside its source.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize, Serializer};
use verbatim_core::{BuiltInModules, Core, GoodModule, ReadModule};
use verbatim_extension_rules::{Judged, Moment, Refusal, Supported, Used, load};
use verbatim_log::Category;
use verbatim_rule_types::{EventAction, Module, ModuleName, Origin, Rule, RuleId};
use verbatim_windows_calls::api::{EntryKind, FilesApi, FolderRead};
use verbatim_windows_calls::start::FileRead;
use verbatim_windows_calls::utf16::Utf16;

/// The folder of the built-in modules, in Core's own.
const BUILT_IN: [&str; 2] = ["extensions", "builtin"];

/// The file that makes a folder there a module.
const MODULE_FILE: &str = "module.toml";

/// Why a path cannot be read off Windows, where some names are no text.
const NOT_TEXT: &str = "the path is not text on this system";

/// What was read of the folder of built-in modules: its listing with each
/// file's text and what it came to, or the listing's error.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LoadedModules {
    /// The folders in it that hold a module's file.
    Listed(Listed),
    /// The Win32 error code Windows gave.
    Code(i32),
    /// The error's text, for an error with no code.
    Text(Utf16),
}

/// The modules' folders, with what they came to.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "Vec<ModuleFolder>")]
pub struct Listed {
    /// All that is written of it: the rest follows from this.
    folders: Vec<ModuleFolder>,
    /// Each module, in the order of their names.
    modules: Vec<ReadModule>,
}

/// What the disk gave of a module's folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ModuleFolder {
    name: Utf16,
    file: ModuleFile,
}

/// A module's file as it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum ModuleFile {
    /// Its text.
    Text(String),
    /// Its bytes are not UTF-8.
    NotUtf8,
    /// The Win32 error code Windows gave.
    Code(i32),
    /// The error's text, for an error with no code.
    Error(Utf16),
}

/// What Windows says of the error `code`.
fn of_code(code: i32) -> String {
    std::io::Error::from_raw_os_error(code).to_string()
}

impl ModuleFile {
    fn of(read: &FileRead<impl AsRef<[u8]>>) -> Self {
        match read {
            FileRead::Blob(bytes) => std::str::from_utf8(bytes.as_ref())
                .map_or(Self::NotUtf8, |text| Self::Text(text.to_owned())),
            FileRead::Code(code) => Self::Code(*code),
            FileRead::Text(text) => Self::Error(text.clone()),
        }
    }
}

impl LoadedModules {
    /// Reads and parses the built-in modules in `folder`, Core's own. Opens
    /// only what the listing names; a file directly in the folder is no module,
    /// and neither is a link, nor a folder without a module's file, which the log
    /// says.
    ///
    /// # Errors
    ///
    /// The miss of a read a replay's recording lacks.
    pub fn read<F: FilesApi<Blob: AsRef<[u8]>>>(
        files: &mut F,
        folder: &Path,
    ) -> Result<Self, F::Miss> {
        let folder = folder.join(BUILT_IN[0]).join(BUILT_IN[1]);
        let Some(path) = Utf16::of_path(&folder) else {
            return Ok(Self::Text(NOT_TEXT.into()));
        };
        let entries = match files.list(&path)? {
            FolderRead::Entries(entries) => entries,
            FolderRead::Code(code) => return Ok(Self::Code(code)),
            FolderRead::Text(text) => return Ok(Self::Text(text)),
        };
        let mut folders = Vec::new();
        for entry in entries {
            match entry.kind {
                EntryKind::Folder => {}
                EntryKind::File => continue,
                EntryKind::Other => {
                    verbatim_log::warning!(
                        Category::General,
                        entry = entry.name.lossy(),
                        "an entry among the built-in modules is a link, not a folder, so it is no \
                         module"
                    );
                    continue;
                }
            }
            let path = entry.name.path();
            let path = path.map(|name| folder.join(name).join(MODULE_FILE));
            let read = match path.as_deref().and_then(Utf16::of_path) {
                Some(path) => files.read(&path)?,
                None => FileRead::Text(NOT_TEXT.into()),
            };
            if read.is_missing() {
                verbatim_log::warning!(
                    Category::General,
                    folder = entry.name.lossy(),
                    "a folder among the built-in modules has no module.toml, so it is no module"
                );
                continue;
            }
            folders.push(ModuleFolder {
                name: entry.name,
                file: ModuleFile::of(&read),
            });
        }
        Ok(Self::Listed(folders.into()))
    }

    /// An empty folder, for a test.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self::Listed(Vec::new().into())
    }

    /// Each module, or `None` where their folder could not be listed.
    #[must_use]
    pub fn modules(&self) -> Option<&[ReadModule]> {
        self.listed().ok()
    }

    /// Each module, or why their folder could not be listed.
    fn listed(&self) -> Result<&[ReadModule], String> {
        match self {
            Self::Listed(listed) => Ok(&listed.modules),
            Self::Code(code) => Err(of_code(*code)),
            Self::Text(text) => Err(text.lossy()),
        }
    }

    /// Logs how many modules and rules loaded, when each rule is judged, by whom and
    /// by what ([`log_rule`]), what the author of a module should change, and each
    /// reason that refused one.
    pub fn log(&self) {
        let modules = match self.listed() {
            Ok(modules) => modules,
            Err(error) => {
                verbatim_log::warning!(
                    Category::General,
                    error,
                    "the folder of the built-in modules could not be read, so none is loaded"
                );
                return;
            }
        };
        let mut loaded = 0_usize;
        let mut rules = 0_usize;
        for read in modules {
            match read.outcome() {
                Ok(good) => {
                    loaded = loaded.saturating_add(1);
                    let module = good.module();
                    rules = rules.saturating_add(module.rule_count());
                    log_module(read.folder(), module);
                    for warning in good.warnings() {
                        verbatim_log::warning!(
                            Category::General,
                            module = read.folder(),
                            %warning,
                            "a rule of a built-in module works, but should be changed"
                        );
                    }
                }
                Err(refusals) => {
                    for refusal in refusals {
                        verbatim_log::warning!(
                            Category::General,
                            module = read.folder(),
                            %refusal,
                            "a built-in module is refused"
                        );
                    }
                }
            }
        }
        verbatim_log::info!(
            Category::General,
            loaded,
            refused = modules.len().saturating_sub(loaded),
            rules,
            "the built-in modules are read"
        );
    }

    /// What Core takes of them, as it starts and at a reload.
    #[must_use]
    pub fn into_built_in(self) -> BuiltInModules {
        match self {
            Self::Listed(listed) => BuiltInModules::Listed(listed.modules),
            Self::Code(code) => BuiltInModules::Unlisted(of_code(code)),
            Self::Text(text) => BuiltInModules::Unlisted(text.lossy()),
        }
    }
}

/// Logs each rule of `module`, whose folder is `folder`.
fn log_module(folder: &str, module: &Module) {
    for Rule { id, rule } in &module.window_rules {
        log_rule(folder, id, rule, false);
    }
    for Rule { id, rule } in &module.refusals {
        log_rule(folder, id, rule, true);
    }
    for Rule { id, rule } in &module.event_rules {
        log_rule(
            folder,
            id,
            rule,
            matches!(rule.action, EventAction::Refuse(_)),
        );
    }
    for Rule { id, rule } in &module.control_rules {
        log_rule(folder, id, rule, false);
    }
}

/// Logs the rule `id`: who judges it and when, a line for each time there is, of
/// which events, and what its match names, which is read only once the cheaper of
/// it leaves the rule possible. A refusal has a line more if it denies anything
/// that a read may fail for: what cannot be read passes no test, so a `not` around
/// that test holds, and the rule refuses. It is no mistake, but the rule's text does
/// not show it.
fn log_rule(folder: &str, id: &RuleId, rule: &impl Judged, is_refusal: bool) {
    let rule_id = id.as_str();
    let mut times: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
    let moments = rule.moments();
    for at in &moments {
        let events = times.entry(judged_at(*at)).or_default();
        events.extend(at.event().map(|event| event.to_string()));
    }
    let asks = rule.asks();
    let names = all_named(asks.iter().map(|(used, _)| *used));
    for ((by, when), events) in times {
        verbatim_log::debug!(
            Category::General,
            module = folder,
            rule = rule_id,
            by,
            when,
            events = (!events.is_empty()).then(|| events.join(", ")),
            names,
            "a rule is loaded"
        );
    }
    if !is_refusal {
        return;
    }
    let may_be_unread = |used: Used| moments.iter().any(|at| !at.always_tells(used));
    let denied = asks
        .iter()
        .filter(|(used, is_denied)| *is_denied && may_be_unread(*used));
    let denied = all_named(denied.map(|(used, _)| *used));
    if !denied.is_empty() {
        verbatim_log::debug!(
            Category::General,
            module = folder,
            rule = rule_id,
            denied,
            "a refusal with a `not` also refuses where what is denied cannot be read"
        );
    }
}

/// The names of these, each once and in order.
fn all_named(used: impl Iterator<Item = Used>) -> String {
    let names: BTreeSet<_> = used.map(Used::name).collect();
    names.into_iter().collect::<Vec<_>>().join(", ")
}

/// Who judges a rule at `at`, and when that is.
const fn judged_at(at: Moment) -> (&'static str, &'static str) {
    match at {
        Moment::Early(_) => ("the listener", "before Core is told of the event"),
        Moment::BackendChosen => ("Core and each reader", "as a window's backend is chosen"),
        Moment::Arrived(_) => ("Core", "as it is told of the event, before any read"),
        Moment::FocusRead(_) => ("Core", "after the read of the focus's object"),
        Moment::Turn(_) => ("Core", "at the event's turn"),
        Moment::ControlRead(_) => ("Core", "as a control is read"),
    }
}

/// Written as what the disk gave.
impl Serialize for Listed {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.folders.serialize(serializer)
    }
}

impl From<Vec<ModuleFolder>> for Listed {
    fn from(folders: Vec<ModuleFolder>) -> Self {
        Self::parsed(folders, &Core::supported())
    }
}

impl Listed {
    /// What `folders` come to in a Verbatim that has what `supported` says.
    fn parsed(folders: Vec<ModuleFolder>, supported: &Supported) -> Self {
        let mut sorted: Vec<_> = folders.iter().collect();
        sorted.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<_> = sorted.iter().map(|each| name(each)).collect();
        let modules = sorted.iter().zip(&names).map(|(folder, name)| {
            let is_same = |other: &&Option<ModuleName>| match (name, other) {
                (Some(name), Some(other)) => name.is_same_folder(other),
                (None, _) | (_, None) => false,
            };
            // Itself is one.
            let is_twice = names.iter().filter(is_same).nth(1).is_some();
            let outcome = outcome(name.as_ref(), is_twice, &folder.file, supported);
            ReadModule::new(folder.name.lossy(), outcome)
        });
        let modules = modules.collect();
        Self { folders, modules }
    }
}

/// The name of the module in `folder`, if it can be one's.
fn name(folder: &ModuleFolder) -> Option<ModuleName> {
    let name = String::from_utf16(folder.name.units()).ok()?;
    ModuleName::new(&name)
}

/// What the file of the module `name` comes to.
fn outcome(
    name: Option<&ModuleName>,
    is_twice: bool,
    file: &ModuleFile,
    supported: &Supported,
) -> Result<GoodModule, Vec<Refusal>> {
    let refused = |reason: String| {
        vec![Refusal {
            rule: None,
            key: String::new(),
            reason,
        }]
    };
    let Some(name) = name else {
        return Err(refused("the folder's name cannot be a module's".to_owned()));
    };
    if is_twice {
        let reason = "another module's folder has the same name but for its case, so neither is \
                      loaded";
        return Err(refused(reason.to_owned()));
    }
    let unread = |error: String| refused(format!("the file could not be read: {error}"));
    let text = match file {
        ModuleFile::Text(text) => text,
        ModuleFile::NotUtf8 => {
            return Err(refused("the file is not UTF-8 text".to_owned()));
        }
        ModuleFile::Code(code) => {
            return Err(unread(of_code(*code)));
        }
        ModuleFile::Error(error) => return Err(unread(error.lossy())),
    };
    let (module, warnings) = load(text, Origin::BuiltIn, supported)?.held();
    Ok(GoodModule::new(name.clone(), module, warnings))
}

#[cfg(test)]
mod tests;
