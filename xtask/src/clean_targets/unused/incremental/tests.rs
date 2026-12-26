use verbatim_test_temp::TempFolder;

use super::super::tests::{incremental, metadata, set_written, symbol, unit, write};
use super::*;

const HASHES: [&str; 3] = ["00000000000000aa", "00000000000000bb", "00000000000000cc"];

/// Ids as large as rustc's.
const IDS: [u64; 3] = [
    0x9f3a_5c01_77d2_e4b6,
    0x0123_4567_89ab_cdef,
    0xfedc_ba98_7654_3210,
];

/// Folders' names, and the digits in the symbols of the programs they are for.
const REAL: [(&str, &str); 2] = [
    ("mockapp-2of69cic5igc0", "f7vECgLsrhk"),
    ("as_in_the_product-3rqtcu833fdja", "lhQV0t8nIVu"),
];

fn temp() -> TempFolder {
    TempFolder::new("xtask-clean-targets-incremental")
}

/// Sorts `debug`'s folders for the used `units` of the crate `app`.
fn sorted(debug: &Path, units: &[&PathBuf]) -> Sorted {
    let used = units
        .iter()
        .map(|unit| ((*unit).clone(), Some("app".to_owned())))
        .collect();
    sort(&debug.join("incremental"), &used).expect("read the folders")
}

fn set<const N: usize>(folders: [&PathBuf; N]) -> BTreeSet<PathBuf> {
    folders.into_iter().cloned().collect()
}

/// Makes the unit whose output is empty, as Clippy's for a program, that
/// cargo ran from `start` to `end`.
fn empty(debug: &Path, hash: &str, start: u64, end: u64) -> PathBuf {
    let unit = unit(debug, "app", hash, ("libapp.rmeta", b""));
    let fingerprint = unit.join("fingerprint");
    set_written(&fingerprint.join("invoked.timestamp"), start);
    write(&fingerprint.join("bin-app"), b"");
    set_written(&fingerprint.join("bin-app"), end);
    unit
}

/// A library, and a program that links it under the same crate name, each
/// have their own folder, and the third folder is unused.
#[test]
fn output_with_an_id_names_its_folder() {
    let temp = temp();
    let debug = temp.path();
    let folders = IDS.map(|id| incremental(debug, "app", id, 1));
    let library = unit(debug, "app", HASHES[0], ("libapp.rmeta", &metadata(IDS[0])));
    // The library's symbol first, and the program's own across two reads.
    let mut symbols = [&[0xff; 100], symbol("app", IDS[0]).as_bytes()].concat();
    symbols.resize((1 << 20) - 9, 0xfe);
    symbols.extend(symbol("app", IDS[1]).as_bytes());
    let program = unit(debug, "app", HASHES[1], ("app.pdb", &symbols));
    let sorted = sorted(debug, &[&library, &program]);
    assert_eq!(sorted.used, set([&folders[0], &folders[1]]));
    assert_eq!(sorted.unused, set([&folders[2]]));
}

/// A unit with an empty output has the folder with a session from its run,
/// the ends included.
#[test]
fn an_empty_output_is_matched_by_its_run() {
    let temp = temp();
    let debug = temp.path();
    let start = 1_798_295_696_884_712;
    let end = start + 130_702;
    let before = incremental(debug, "app", IDS[0], start - 1);
    let first = incremental(debug, "app", IDS[1], start);
    let last = incremental(debug, "app", IDS[2], end);
    let after = incremental(debug, "app", 5, end + 1);
    let unit = empty(debug, HASHES[0], start, end);
    let sorted = sorted(debug, &[&unit]);
    assert_eq!(
        sorted.used,
        set([&first, &last]),
        "either may be its folder"
    );
    assert_eq!(sorted.unused, set([&before, &after]));
}

/// While one used unit of a crate has no folder found, for whatever reason,
/// no folder of that name is unused; other crates' are still told apart.
#[test]
fn an_unmatched_unit_leaves_its_crates_folders_unsure() {
    let start = 1_000_000;
    let none = |debug: &Path| unit(debug, "app", HASHES[1], ("app.d", b""));
    let other_format = |debug: &Path| {
        let bytes = [b"later".as_slice(), &metadata(IDS[1])].concat();
        unit(debug, "app", HASHES[1], ("libapp.rmeta", &bytes))
    };
    let gone = |debug: &Path| {
        let bytes = metadata(77);
        unit(debug, "app", HASHES[1], ("libapp.rmeta", &bytes))
    };
    let no_symbol = |debug: &Path| {
        let bytes = symbol("other", IDS[1]);
        unit(debug, "app", HASHES[1], ("app.pdb", bytes.as_bytes()))
    };
    let no_session = |debug: &Path| empty(debug, HASHES[1], start, start + 1);
    let makers: [&dyn Fn(&Path) -> PathBuf; 5] =
        [&none, &other_format, &gone, &no_symbol, &no_session];
    for (case, make) in makers.into_iter().enumerate() {
        let temp = temp();
        let debug = temp.path();
        let used = incremental(debug, "app", IDS[0], 1);
        incremental(debug, "app", IDS[1], 1);
        let other = incremental(debug, "other", IDS[2], 1);
        let library = unit(debug, "app", HASHES[0], ("libapp.rmeta", &metadata(IDS[0])));
        let sorted = sorted(debug, &[&library, &make(debug)]);
        assert_eq!(sorted.used, set([&used]), "case {case}");
        assert_eq!(sorted.unused, set([&other]), "case {case}");
    }
}

/// The names and ids of a folder and its unit, as rustc 1.101.0 wrote them.
#[test]
fn ids_are_read_as_rustc_writes_them() {
    assert_eq!(
        parse("as_in_the_product-1toeuocbf7yg6").map(|(name, _)| name),
        Some("as_in_the_product")
    );
    for (folder, digits) in REAL {
        let (_, id) = parse(folder).expect("a folder's name");
        assert_eq!(base_62(digits), Some(id), "{folder}");
    }
    assert_eq!(parse("app-short"), None);
    assert_eq!(parse("app-zzzzzzzzzzzzz"), None, "more than an id can be");
    assert_eq!(base_62("zzzzzzzzzzzzz"), None);
    assert_eq!(base_62("a_b"), None);
}
