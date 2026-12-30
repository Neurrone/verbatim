//! The pinned portable releases of the programs that scenarios drive and
//! Windows does not have: each is downloaded with Windows' own `curl.exe`,
//! checked against its pinned SHA-256, and unpacked with Windows' own
//! `tar.exe` into a folder of its own under the stage, where it keeps its
//! settings too, apart from any the machine's user has installed.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use sha2::{Digest as _, Sha256};

/// One program's pinned release.
#[derive(Debug)]
pub struct Release {
    /// The program's name.
    pub name: &'static str,
    /// Its version.
    pub version: &'static str,
    /// What its folder's name has before the version.
    pub prefix: &'static str,
    /// The executable a scenario starts, inside that folder.
    pub executable: &'static str,
    /// The empty file, inside that folder, whose presence has the program keep
    /// its settings there.
    pub marker: &'static str,
    /// Where the zip archive of a version, which holds one folder, is served.
    pub url: fn(version: &str) -> String,
    /// The archive's SHA-256, in lowercase hex.
    pub sha256: &'static str,
}

impl Release {
    /// The folder, under the stage, that holds it unpacked.
    pub(crate) fn folder(&self) -> String {
        format!("{}-{}", self.prefix, self.version)
    }
}

/// The file written last when the release has been unpacked, holding the
/// archive's SHA-256: a folder without it, or with another hash, is
/// unpacked again.
const STAMP: &str = "verbatim-release.sha256";

/// Makes sure `release` is unpacked, in portable mode, in its
/// folder under `stage_dir`, downloading and checking it when it is
/// missing or was unpacked from another archive, and returns that folder.
/// An unpacked release is left as it is, settings included; a scenario
/// clears the settings before it starts the program.
///
/// # Errors
///
/// Returns an error if the download fails, the archive's SHA-256 is not the
/// pinned one, unpacking fails, or the archive does not hold exactly one
/// folder with its executable.
pub fn prepare(release: &Release, stage_dir: &Path) -> io::Result<PathBuf> {
    let name = release.folder();
    let url = (release.url)(release.version);
    let folder = stage_dir.join(&name);
    let stamp = folder.join(STAMP);
    if fs::read_to_string(&stamp).is_ok_and(|hash| hash.trim() == release.sha256)
        && folder.join(release.executable).is_file()
        && folder.join(release.marker).is_file()
    {
        return Ok(folder);
    }
    fs::create_dir_all(stage_dir)?;
    let archive = stage_dir.join(format!("{name}.zip"));
    let unpacked = stage_dir.join(format!("{name}.unpacking"));
    remove_dir_if_present(&unpacked)?;
    remove_dir_if_present(&folder)?;

    println!(
        "downloading {} {} from {url}",
        release.name, release.version
    );
    run(Command::new(system_tool("curl.exe"))
        .args([
            "--location",
            "--fail",
            "--silent",
            "--show-error",
            "--output",
        ])
        .arg(&archive)
        .arg(&url))?;
    let actual = sha256(&archive)?;
    if actual != release.sha256 {
        fs::remove_file(&archive)?;
        return Err(io::Error::other(format!(
            "{url} has SHA-256 {actual}, not the pinned {}",
            release.sha256
        )));
    }

    fs::create_dir_all(&unpacked)?;
    run(Command::new(system_tool("tar.exe"))
        .arg("-xf")
        .arg(&archive)
        .arg("-C")
        .arg(&unpacked))?;
    // The archive holds one folder, with the executable in it.
    let mut roots = Vec::new();
    for entry in fs::read_dir(&unpacked)? {
        let path = entry?.path();
        if path.join(release.executable).is_file() {
            roots.push(path);
        }
    }
    let [root] = roots.as_slice() else {
        return Err(io::Error::other(format!(
            "{url} holds {} folders with {}, not one",
            roots.len(),
            release.executable
        )));
    };
    fs::rename(root, &folder)?;
    fs::remove_dir_all(&unpacked)?;
    fs::remove_file(&archive)?;
    let marker = folder.join(release.marker);
    if let Some(parent) = marker.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(marker, b"")?;
    fs::write(&stamp, release.sha256)?;
    Ok(folder)
}

/// Deletes `dir` and everything in it, when it exists.
fn remove_dir_if_present(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The SHA-256 of the file at `path`, in lowercase hex.
fn sha256(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let mut hex = String::with_capacity(64);
    for byte in hasher.finalize() {
        // Writing to a String cannot fail.
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

/// A program Windows ships in `System32`, by its full path: under Git Bash
/// a bare `tar` is GNU tar, which reads `C:\...` as a remote host.
fn system_tool(name: &str) -> PathBuf {
    let system_root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&system_root).join("System32").join(name)
}

/// Runs `command`, failing unless it succeeds.
fn run(command: &mut Command) -> io::Result<()> {
    let status = command
        .creation_flags(crate::CREATE_NO_WINDOW)
        .status()
        .map_err(|error| io::Error::other(format!("could not run {command:?}: {error}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("{command:?} failed: {status}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_s_sha256_is_lowercase_hex() {
        let dir = verbatim_test_temp::TempFolder::new("e2e-windows-terminal-hash");
        let file = dir.join("abc");
        fs::write(&file, b"abc").expect("writes the file");
        assert_eq!(
            sha256(&file).expect("hashes the file"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
