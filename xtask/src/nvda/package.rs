//! The add-on's package: its files in a stored zip.

use std::path::Path;
use std::{fs, io};

use super::workspace_root;

/// The add-on's source directory, relative to the workspace root.
pub(super) const SOURCE_DIR: &str = "nvda-addon/src";
/// The committed package, relative to the workspace root.
pub(super) const PACKAGE: &str = "nvda-addon/verbatimTranscript.nvda-addon";

pub(super) fn build() -> io::Result<()> {
    let root = workspace_root();
    let package = package_bytes(&root.join(SOURCE_DIR))?;
    fs::write(root.join(PACKAGE), package)?;
    println!("xtask nvda: wrote {PACKAGE}");
    Ok(())
}

/// Packs every file under `source` into the add-on's zip bytes, each as it
/// is checked out, with the line feeds `.gitattributes` gives every
/// checkout.
fn package_bytes(source: &Path) -> io::Result<Vec<u8>> {
    let mut files = Vec::new();
    collect_files(source, source, &mut files)?;
    files.sort();
    let mut entries = Vec::with_capacity(files.len());
    for name in files {
        let bytes = fs::read(source.join(&name))?;
        entries.push((name, bytes));
    }
    Ok(stored_zip(&entries))
}

/// Appends the path of every file under `dir`, relative to `base` and
/// joined with forward slashes as zip requires.
fn collect_files(base: &Path, dir: &Path, files: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            // Python's bytecode cache, if NVDA or a check ever ran in place.
            if path.file_name().is_some_and(|name| name == "__pycache__") {
                continue;
            }
            collect_files(base, &path, files)?;
        } else {
            let relative = path.strip_prefix(base).map_err(io::Error::other)?;
            let parts: Vec<_> = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect();
            files.push(parts.join("/"));
        }
    }
    Ok(())
}

/// A zip archive of `entries`, each stored without compression, with the
/// earliest date zip can express (1980-01-01, 00:00) so the bytes depend
/// only on the names and contents.
fn stored_zip(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    const DOS_DATE_1980_01_01: u16 = (1 << 5) | 1;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = u32::try_from(out.len()).expect("the add-on is far below 4 GiB");
        let crc = crc32(data);
        let size = u32::try_from(data.len()).expect("each file is far below 4 GiB");
        let name_len = u16::try_from(name.len()).expect("paths are short");
        // Local file header: signature, version needed 2.0, flags (bit 11:
        // UTF-8 names), method 0 (stored), time, date, crc, sizes, lengths.
        out.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        for field in [20_u16, 1 << 11, 0, 0, DOS_DATE_1980_01_01] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        for field in [crc, size, size] {
            out.extend_from_slice(&field.to_le_bytes());
        }
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        // Central directory header: as above, plus version made by,
        // comment length, disk number, attributes, and the local offset.
        central.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
        for field in [20_u16, 20, 1 << 11, 0, 0, DOS_DATE_1980_01_01] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        for field in [crc, size, size] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        for field in [name_len, 0, 0, 0, 0] {
            central.extend_from_slice(&field.to_le_bytes());
        }
        central.extend_from_slice(&0_u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let central_offset = u32::try_from(out.len()).expect("the add-on is far below 4 GiB");
    let central_size = u32::try_from(central.len()).expect("the add-on is far below 4 GiB");
    let count = u16::try_from(entries.len()).expect("the add-on has few files");
    out.extend_from_slice(&central);
    // End of central directory record.
    out.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    for field in [0_u16, 0, count, count] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

/// CRC-32 as zip uses it (IEEE 802.3, reflected, polynomial 0xEDB88320).
fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn committed_package_matches_its_source() {
        let root = workspace_root();
        let expected = package_bytes(&root.join(SOURCE_DIR)).unwrap();
        let committed = fs::read(root.join(PACKAGE)).unwrap_or_default();
        assert!(
            committed == expected,
            "{PACKAGE} does not match {SOURCE_DIR}; run `cargo xtask nvda build` and commit the result"
        );
    }
}
