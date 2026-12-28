//! The built-in modules' folder as Core's shell read it, and what it came to:
//! `extensions/builtin` beside the program, each folder there with a
//! `module.toml` a module, named as its folder is.
//!
//! What came from the disk is what is written of it; the live read and the
//! replay's decoding both parse that, by [`parsed`], so nothing parsed is
//! recorded beside its source.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize, Serializer};
use verbatim_core::{BuiltInModules, Core};
use verbatim_extension_rules::{Refusal, Supported, Warning, load};
use verbatim_log::Category;
use verbatim_rule_types::{Module, ModuleName, Origin};
use verbatim_windows_calls::api::{EntryKind, FilesApi, FolderRead};
use verbatim_windows_calls::start::FileRead;
use verbatim_windows_calls::utf16::Utf16;

/// The folder of the built-in modules, in Core's own.
const BUILT_IN: [&str; 2] = ["extensions", "builtin"];

/// The file that makes a folder there a module.
const MODULE_FILE: &str = "module.toml";

/// Why a path cannot be read off Windows, where some names are no text.
const NOT_TEXT: &str = "the path is not text on this system";

/// What was read of the folder of built-in modules, with what it came to.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "OnDisk")]
pub struct LoadedModules {
    /// All that is written of it: the rest follows from this.
    disk: OnDisk,
    /// Each module, in the order of their names; `None` where the folder could
    /// not be listed.
    modules: Option<Vec<LoadedModule>>,
}

/// One module's folder, and what its file came to.
#[derive(Debug, PartialEq, Eq)]
pub struct LoadedModule {
    /// The folder's name, as the listing gave it.
    pub folder: String,
    /// The module, or every reason it was refused for.
    pub outcome: Result<Good, Vec<Refusal>>,
}

/// A module that loaded.
#[derive(Debug, PartialEq, Eq)]
pub struct Good {
    /// Its name.
    pub name: ModuleName,
    /// Its rules.
    pub module: Arc<Module>,
    /// What its author should change though it works.
    pub warnings: Vec<Warning>,
}

/// What the disk gave: the folder's listing with each file's text, or its
/// error.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum OnDisk {
    /// The folders in it that hold a module's file.
    Listed(Vec<ModuleFolder>),
    /// The Win32 error code Windows gave.
    Code(i32),
    /// The error's text, for an error with no code.
    Text(Utf16),
}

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
    /// and neither is a folder without a module's file.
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
            return Ok(OnDisk::Text(NOT_TEXT.into()).into());
        };
        let entries = match files.list(&path)? {
            FolderRead::Entries(entries) => entries,
            FolderRead::Code(code) => return Ok(OnDisk::Code(code).into()),
            FolderRead::Text(text) => return Ok(OnDisk::Text(text).into()),
        };
        let mut folders = Vec::new();
        for entry in entries {
            if entry.kind != EntryKind::Folder {
                continue;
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
        Ok(OnDisk::Listed(folders).into())
    }

    /// An empty folder, for a test.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        OnDisk::Listed(Vec::new()).into()
    }

    /// Each module, or `None` where their folder could not be listed.
    #[must_use]
    pub fn modules(&self) -> Option<&[LoadedModule]> {
        self.modules.as_deref()
    }

    /// Logs how many modules and rules loaded, and each reason that refused
    /// another.
    pub fn log(&self) {
        let Some(modules) = &self.modules else {
            let error = match &self.disk {
                OnDisk::Code(code) => std::io::Error::from_raw_os_error(*code).to_string(),
                OnDisk::Text(text) => text.lossy(),
                OnDisk::Listed(_) => String::new(),
            };
            verbatim_log::warning!(
                Category::General,
                error,
                "the folder of the built-in modules could not be read, so none is loaded"
            );
            return;
        };
        let mut loaded = 0_usize;
        let mut rules = 0_usize;
        for LoadedModule { folder, outcome } in modules {
            match outcome {
                Ok(good) => {
                    loaded = loaded.saturating_add(1);
                    rules = rules.saturating_add(good.module.rule_count());
                }
                Err(refusals) => {
                    for refusal in refusals {
                        verbatim_log::warning!(
                            Category::General,
                            module = folder,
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

    /// What Core starts with of them.
    #[must_use]
    pub fn into_built_in(self) -> BuiltInModules {
        let Some(modules) = self.modules else {
            return BuiltInModules::Unlisted;
        };
        let mut loaded = BTreeMap::new();
        let mut refused = Vec::new();
        for LoadedModule { folder, outcome } in modules {
            // Why it was refused is in the log.
            if let Ok(good) = outcome {
                loaded.insert(good.name, good.module);
            } else {
                refused.push(folder);
            }
        }
        BuiltInModules::Listed { loaded, refused }
    }
}

/// Written as what the disk gave.
impl Serialize for LoadedModules {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.disk.serialize(serializer)
    }
}

impl From<OnDisk> for LoadedModules {
    fn from(disk: OnDisk) -> Self {
        parsed(disk, &Core::supported())
    }
}

/// What `disk` comes to in a Verbatim that has what `supported` says.
fn parsed(disk: OnDisk, supported: &Supported) -> LoadedModules {
    let modules = match &disk {
        OnDisk::Code(_) | OnDisk::Text(_) => None,
        OnDisk::Listed(folders) => {
            let mut folders: Vec<_> = folders.iter().collect();
            folders.sort_by(|a, b| a.name.cmp(&b.name));
            let names: Vec<_> = folders.iter().map(|each| name(each)).collect();
            let modules = folders.iter().zip(&names).map(|(folder, name)| {
                let is_same = |other: &&Option<ModuleName>| match (name, other) {
                    (Some(name), Some(other)) => name.is_same_folder(other),
                    (None, _) | (_, None) => false,
                };
                // Itself is one.
                let is_twice = names.iter().filter(is_same).nth(1).is_some();
                LoadedModule {
                    folder: folder.name.lossy(),
                    outcome: outcome(name.as_ref(), is_twice, &folder.file, supported),
                }
            });
            Some(modules.collect())
        }
    };
    LoadedModules { disk, modules }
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
) -> Result<Good, Vec<Refusal>> {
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
            let error = std::io::Error::from_raw_os_error(*code);
            return Err(unread(error.to_string()));
        }
        ModuleFile::Error(error) => return Err(unread(error.lossy())),
    };
    let (module, warnings) = load(text, Origin::BuiltIn, supported)?.held(Origin::BuiltIn);
    Ok(Good {
        name: name.clone(),
        module: Arc::new(module),
        warnings,
    })
}

#[cfg(test)]
mod tests;
