//! Function names for addresses a trace recorded, through Windows' own
//! `DbgHelp`, which needs nothing installed: an image whose PDB is where its
//! build left it (Verbatim's own) is named from the PDB, and any other from
//! its exported functions, the nearest export below the address, which for
//! a system library is a hint at best, unless `--symbol-server` fetched its
//! PDB from Microsoft's public symbol server (`server.rs`). The kernel's
//! images (`ntoskrnl.exe`, `win32kfull.sys`, drivers) are named the same
//! way, loaded at the bases the trace recorded.
//!
//! A name is sure only when debug information says which addresses its
//! function covers. A public symbol or an export has only a start, so a
//! function without one of its own takes the name of the one before it: a
//! private function of a third-party crate, which the development build
//! gives no debug information, or one of a system library's. [`Name`] keeps
//! the two apart. In an optimized build even a sure name may be a twin's: the
//! linker keeps one copy of functions with identical code (`/OPT:ICF`). Names of
//! both kinds are read from the program that is at the traced path now, so a
//! trace is read before the next build replaces it: after one, even a sure name
//! can be wrong.
//!
//! The trace names each image by its path on a device
//! (`\Device\HarddiskVolume3\...`), turned into a drive path through the
//! system's DOS device names; the kernel's are under `\SystemRoot\` (the
//! Windows folder) or `\??\` (a drive path). Each traced process gets its own `DbgHelp`
//! session (the kernel's images one of their own, as process 0), keyed by a
//! made-up handle as `DbgHelp` allows when it is not
//! asked to read a live process, since processes load images at the same
//! addresses.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Storage::FileSystem::QueryDosDeviceW;
use windows::Win32::System::Diagnostics::Debug::{
    SYMBOL_INFOW, SYMOPT_DEFERRED_LOADS, SYMOPT_FAIL_CRITICAL_ERRORS, SYMOPT_NO_PROMPTS,
    SYMOPT_UNDNAME, SymCleanup, SymFromAddrW, SymInitializeW, SymLoadModuleExW, SymSetOptions,
    SymSetSearchPathW,
};
use windows::core::PCWSTR;

use crate::server::Server;

/// The longest name read, in UTF-16 units.
const MAX_NAME: usize = 1024;

/// Held by each test that calls `DbgHelp`, which one thread at a time may
/// call and whose options are the whole process's: `cargo test` runs a
/// package's tests in one process.
#[cfg(test)]
pub static DBGHELP: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// One image loaded in a process: its base, size and path on a device.
pub struct Image<'a> {
    pub base: u64,
    pub size: u64,
    pub path: &'a str,
}

/// `DbgHelp`'s tag for a function described by debug information
/// (`SymTagFunction` in the Debug Interface Access SDK's `cvconst.h`).
const FUNCTION_TAG: u32 = 5;

/// What `DbgHelp` knows of the code at an address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    /// The function holding the address, from debug information.
    Function(String),
    /// The nearest public symbol or export at or below the address, which
    /// may be another function's.
    Near(String),
}

impl Name {
    /// `name` as `DbgHelp` gave it for an address `displacement` bytes past
    /// its start: sure only for a function whose `size` bytes reach there.
    /// A Rust symbol, which `DbgHelp` leaves encoded, is read as the path it
    /// stands for, without its hash.
    pub fn new(name: &str, tag: u32, size: u32, displacement: u64) -> Self {
        let name = rustc_demangle::try_demangle(name)
            .map_or_else(|_| name.to_owned(), |path| format!("{path:#}"));
        if tag == FUNCTION_TAG && displacement < u64::from(size) {
            Self::Function(name)
        } else {
            Self::Near(name)
        }
    }
}

/// Names addresses, loading each image's symbols the first time one of its
/// addresses is asked for.
pub struct Symbols {
    /// Each drive's device name and its drive, such as
    /// `\Device\HarddiskVolume3` and `C:`.
    drives: Vec<(String, String)>,
    /// The processes whose `DbgHelp` session was started.
    sessions: HashSet<u32>,
    /// The images loaded into each process's session.
    loaded: HashSet<(u32, u64)>,
    /// The folders each process's session searches for PDBs: those of the
    /// images loaded into it, since a Rust binary names its PDB without a
    /// folder, after the folders given for every image.
    folders: HashMap<u32, Vec<String>>,
    /// Folders searched for every image's PDB, for images run from a copy
    /// without its PDB (the end-to-end harness's stage).
    given: Vec<String>,
    /// The symbol server's PDBs, when asked for.
    server: Option<Server>,
    /// The Windows folder, which the kernel's image paths start from.
    system_root: String,
    names: HashMap<(u32, u64), Option<Name>>,
}

impl Symbols {
    /// Names addresses, searching `given` for every image's PDB as well as
    /// the image's own folder and, with `server`, the PDB it fetched.
    pub fn new(given: Vec<String>, server: Option<Server>) -> Self {
        // SAFETY: sets process-wide `DbgHelp` options; no pointer is passed.
        unsafe {
            SymSetOptions(
                SYMOPT_UNDNAME
                    | SYMOPT_DEFERRED_LOADS
                    | SYMOPT_FAIL_CRITICAL_ERRORS
                    | SYMOPT_NO_PROMPTS,
            );
        }
        Self {
            drives: drives(),
            sessions: HashSet::new(),
            loaded: HashSet::new(),
            folders: HashMap::new(),
            given,
            server,
            system_root: std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned()),
            names: HashMap::new(),
        }
    }

    /// What names `address` in `image` of `process` (0 for the kernel's
    /// images), or `None` when `DbgHelp` has none (an
    /// image that cannot be read).
    pub fn name(&mut self, process: u32, address: u64, image: &Image<'_>) -> Option<Name> {
        if let Some(name) = self.names.get(&(process, address)) {
            return name.clone();
        }
        let name = self.look_up(process, address, image);
        self.names.insert((process, address), name.clone());
        name
    }

    fn look_up(&mut self, process: u32, address: u64, image: &Image<'_>) -> Option<Name> {
        let path = self.drive_path(image.path)?;
        let session = session(process);
        if !self.sessions.contains(&process) {
            // SAFETY: a made-up handle, as `DbgHelp` allows when it is not
            // asked to read the process; no search path.
            unsafe { SymInitializeW(session, PCWSTR::null(), false) }.ok()?;
            self.sessions.insert(process);
        }
        if self.loaded.insert((process, image.base)) {
            let mut wanted = vec![
                path.rsplit_once('\\')
                    .map_or("", |(folder, _)| folder)
                    .to_owned(),
            ];
            if let Some(folder) = self.server.as_mut().and_then(|server| server.folder(&path)) {
                wanted.push(folder.display().to_string());
            }
            let folders = self
                .folders
                .entry(process)
                .or_insert_with(|| self.given.clone());
            let known = folders.len();
            for folder in wanted {
                if !folders.contains(&folder) {
                    folders.push(folder);
                }
            }
            if folders.len() != known {
                let joined: Vec<u16> = folders
                    .join(";")
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                // SAFETY: a NUL-terminated search path alive across the
                // call, for a session initialized above.
                let _ = unsafe { SymSetSearchPathW(session, PCWSTR(joined.as_ptr())) };
            }
            let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
            // SAFETY: a NUL-terminated path alive across the call; the
            // session was initialized above. A failed load leaves the image
            // unnamed.
            unsafe {
                SymLoadModuleExW(
                    session,
                    None,
                    PCWSTR(wide.as_ptr()),
                    PCWSTR::null(),
                    image.base,
                    u32::try_from(image.size).unwrap_or(u32::MAX),
                    None,
                    None,
                )
            };
        }
        // SYMBOL_INFOW is followed by its name: room for MAX_NAME units,
        // in a buffer of u64s so the structure is aligned.
        let words = (size_of::<SYMBOL_INFOW>() + MAX_NAME * 2).div_ceil(8);
        let mut buffer = vec![0u64; words];
        let info = buffer.as_mut_ptr().cast::<SYMBOL_INFOW>();
        let header = SYMBOL_INFOW {
            SizeOfStruct: u32::try_from(size_of::<SYMBOL_INFOW>()).unwrap_or(0),
            MaxNameLen: u32::try_from(MAX_NAME).unwrap_or(0),
            ..SYMBOL_INFOW::default()
        };
        // SAFETY: `info` points at an aligned buffer at least as large as
        // the structure.
        unsafe { info.write(header) };
        let mut displacement = 0u64;
        // SAFETY: the buffer holds the structure and MaxNameLen units after
        // it; the call writes no more.
        unsafe { SymFromAddrW(session, address, Some(&raw mut displacement), info) }.ok()?;
        // SAFETY: the call wrote the structure.
        let written = unsafe { info.read() };
        let length = usize::try_from(written.NameLen).unwrap_or(0).min(MAX_NAME);
        // SAFETY: the name starts at the structure's `Name` field, inside
        // the buffer.
        let name = unsafe { (&raw const (*info).Name).cast::<u16>() };
        // SAFETY: the call wrote `NameLen` units from there, within
        // `MaxNameLen`, which the buffer has room for.
        let units = unsafe { std::slice::from_raw_parts(name, length) };
        Some(Name::new(
            &String::from_utf16_lossy(units),
            written.Tag,
            written.Size,
            displacement,
        ))
    }

    /// `path` as the trace names it, on a device, under `\SystemRoot\` or
    /// as `\??\<drive path>`, as a path on a drive, or `None` for one on no
    /// drive.
    fn drive_path(&self, path: &str) -> Option<String> {
        const SYSTEM_ROOT: &str = r"\SystemRoot\";
        if path
            .get(..SYSTEM_ROOT.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(SYSTEM_ROOT))
        {
            return Some(format!(
                r"{}\{}",
                self.system_root,
                &path[SYSTEM_ROOT.len()..]
            ));
        }
        if let Some(rest) = path.strip_prefix(r"\??\") {
            return Some(rest.to_owned());
        }
        self.drives.iter().find_map(|(device, drive)| {
            let rest = path.strip_prefix(device.as_str())?;
            rest.starts_with('\\').then(|| format!("{drive}{rest}"))
        })
    }
}

impl Drop for Symbols {
    /// Ends the sessions, which `DbgHelp` keeps for the process otherwise.
    fn drop(&mut self) {
        for &process in &self.sessions {
            // SAFETY: a session this value initialized, ended once.
            let _ = unsafe { SymCleanup(session(process)) };
        }
    }
}

/// The made-up handle naming `process`'s `DbgHelp` session.
fn session(process: u32) -> HANDLE {
    HANDLE((process as usize + 0x1_0000) as *mut c_void)
}

/// Each drive letter's device name.
fn drives() -> Vec<(String, String)> {
    let mut drives = Vec::new();
    for letter in b'A'..=b'Z' {
        let drive = format!("{}:", char::from(letter));
        let wide: Vec<u16> = drive.encode_utf16().chain(std::iter::once(0)).collect();
        let mut target = [0u16; 512];
        // SAFETY: a NUL-terminated drive name and a buffer the call fills,
        // returning how many units it wrote.
        let written = unsafe { QueryDosDeviceW(PCWSTR(wide.as_ptr()), Some(&mut target)) };
        if written == 0 {
            continue;
        }
        let end = target.iter().position(|&unit| unit == 0).unwrap_or(0);
        drives.push((String::from_utf16_lossy(&target[..end]), drive));
    }
    drives
}
