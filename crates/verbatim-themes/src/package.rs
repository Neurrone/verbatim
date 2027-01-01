//! Theme packages: a theme's directory zipped. Only the files a theme is made of are read or written:
//! plain file names, no directories, within fixed limits, so a package can
//! neither write outside the theme's directory nor fill the disk.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::is_plain_file_name;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// The most a package may hold.
struct Limits {
    files: usize,
    /// Of one file, unpacked.
    file_bytes: u64,
    /// Of all the files together, unpacked.
    total_bytes: u64,
}

const LIMITS: Limits = Limits {
    files: 256,
    file_bytes: 16 * 1024 * 1024,
    total_bytes: 64 * 1024 * 1024,
};

/// One file of a package: its plain file name and its contents.
pub(crate) type PackedFile = (String, Vec<u8>);

/// Reads the files of the package at `path` whose names `wanted` accepts.
///
/// A package holds its files at its top level, or inside one top-level
/// folder, as zipping a directory makes it; files `manifest` locates the
/// package by. Anything else (other folders, names with a directory in
/// them) is left out.
pub(crate) fn read(
    path: &Path,
    manifest: &str,
    wanted: impl Fn(&str) -> bool,
) -> Result<Vec<PackedFile>, String> {
    read_within(&LIMITS, path, manifest, wanted)
}

fn read_within(
    limits: &Limits,
    path: &Path,
    manifest: &str,
    wanted: impl Fn(&str) -> bool,
) -> Result<Vec<PackedFile>, String> {
    let file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut archive =
        ZipArchive::new(io::BufReader::new(file)).map_err(|error| error.to_string())?;
    if archive.len() > limits.files {
        return Err(format!("more than {} files", limits.files));
    }
    let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    let prefix = if names.iter().any(|name| name == manifest) {
        String::new()
    } else {
        let mut folders = names
            .iter()
            .filter_map(|name| name.split_once('/').map(|(folder, _)| folder))
            .collect::<Vec<_>>();
        folders.sort_unstable();
        folders.dedup();
        match folders.as_slice() {
            [folder]
                if names
                    .iter()
                    .any(|name| *name == format!("{folder}/{manifest}")) =>
            {
                format!("{folder}/")
            }
            _ => return Err(format!("no {manifest}")),
        }
    };
    let mut files = Vec::new();
    let mut total = 0_u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(name) = entry.name().strip_prefix(&prefix).map(str::to_owned) else {
            continue;
        };
        if !is_plain_file_name(&name) || !wanted(&name) {
            continue;
        }
        let mut contents = Vec::new();
        (&mut entry)
            .take(limits.file_bytes.saturating_add(1))
            .read_to_end(&mut contents)
            .map_err(|error| format!("{name}: {error}"))?;
        // A length past `u64` saturates, and is refused as too large below.
        let size = u64::try_from(contents.len()).unwrap_or(u64::MAX);
        if size > limits.file_bytes {
            return Err(format!("{name} is larger than {} bytes", limits.file_bytes));
        }
        total = total.saturating_add(size);
        if total > limits.total_bytes {
            return Err(format!("more than {} bytes", limits.total_bytes));
        }
        files.push((name, contents));
    }
    Ok(files)
}

/// Writes a package at `path` holding `files`, each a plain file name and
/// its contents, at the package's top level.
pub(crate) fn write(path: &Path, files: &[PackedFile]) -> Result<(), String> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let result = write_to(&temp, files).and_then(|()| {
        // On Windows, std::fs::rename replaces an existing destination.
        fs::rename(&temp, path).map_err(|error| error.to_string())
    });
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn write_to(path: &Path, files: &[PackedFile]) -> Result<(), String> {
    let file = fs::File::create(path).map_err(|error| error.to_string())?;
    let mut zip = ZipWriter::new(io::BufWriter::new(file));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, contents) in files {
        zip.start_file(name.as_str(), options)
            .map_err(|error| error.to_string())?;
        zip.write_all(contents)
            .map_err(|error| format!("{name}: {error}"))?;
    }
    let mut writer = zip.finish().map_err(|error| error.to_string())?;
    writer.flush().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use verbatim_test_temp::TempFolder;

    /// Each limit takes what is exactly at it and refuses one more. A file is read no
    /// further than the byte that is too many, however much it unpacks to: the end of
    /// one whose checksum is wrong would be another error.
    #[test]
    fn a_package_over_a_limit_is_refused() {
        let root = TempFolder::new("config-package-limits");
        let path = root.join("package.zip");
        let limits = Limits {
            files: 3,
            file_bytes: 10,
            total_bytes: 16,
        };
        for (sizes, read) in [
            (vec![1, 1, 1], Ok(3)),
            (vec![1, 1, 1, 1], Err("more than 3 files")),
            (vec![1, 10], Ok(2)),
            (vec![1, 11], Err("1.wav is larger than 10 bytes")),
            (vec![6, 10], Ok(2)),
            (vec![7, 10], Err("more than 16 bytes")),
        ] {
            let files: Vec<PackedFile> = sizes
                .iter()
                .enumerate()
                .map(|(at, size)| (format!("{at}.wav"), vec![0; *size]))
                .collect();
            write(&path, &files).expect("writes");
            let found = read_within(&limits, &path, "0.wav", |_| true);
            let found = found.map(|files| files.len());
            assert_eq!(found, read.map_err(str::to_owned), "{sizes:?}");
        }

        write(&path, &[("0.wav".to_owned(), vec![0; 11])]).expect("writes");
        let mut bytes = fs::read(&path).expect("reads");
        // The checksum is 16 bytes into the file's entry in the archive's directory.
        let entry = bytes.windows(4).position(|four| four == b"PK\x01\x02");
        bytes[entry.expect("an entry") + 16] ^= 1;
        fs::write(&path, bytes).expect("writes");
        let found = read_within(&limits, &path, "0.wav", |_| true);
        let too_large = "0.wav is larger than 10 bytes".to_owned();
        assert_eq!(found.map(|files| files.len()), Err(too_large));
    }
}
