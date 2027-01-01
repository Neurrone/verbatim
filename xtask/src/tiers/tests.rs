//! The tiers' rules over made graphs and made metadata.

use super::*;

/// A graph of `members` and third-party `others`, with `edges` between
/// them by name, each package's id its name.
fn graph(members: &[&str], others: &[&str], edges: &[(&str, &str)]) -> Graph {
    let mut graph = Graph::default();
    for (names, member) in [(members, true), (others, false)] {
        for name in names {
            graph
                .packages
                .insert((*name).to_owned(), ((*name).to_owned(), member));
            graph.edges.insert((*name).to_owned(), Vec::new());
            graph.dev_edges.insert((*name).to_owned(), Vec::new());
        }
    }
    for (from, to) in edges {
        graph
            .edges
            .get_mut(*from)
            .expect("a package of the graph")
            .push((*to).to_owned());
    }
    graph
}

const TEST_TIERS: &[(Tier, &[&str])] = &[
    (Tier::Vocabulary, &["model", "core", WORKSPACE_HACK]),
    (Tier::Logic, &["outpost-logic", "listener-logic"]),
    (Tier::Windows, &["outpost", "listener", "win32"]),
    (Tier::Tool, &["xtask"]),
];

const TEST_ROLES: &[&[&str]] = &[
    &["outpost", "outpost-logic"],
    &["listener", "listener-logic"],
];

const ALL: &[&str] = &[
    "model",
    "core",
    WORKSPACE_HACK,
    "outpost-logic",
    "listener-logic",
    "outpost",
    "listener",
    "win32",
    "xtask",
];

/// The offences of the features of a package `name`, and of those its
/// dependencies turn on.
fn offences_of(name: &str, features: &Value, dependencies: &Value) -> Vec<String> {
    let metadata = serde_json::json!({ "packages": [{
        "name": name,
        "features": features,
        "dependencies": dependencies,
    }]});
    test_feature_offences(&metadata, TEST_TIERS)
}

/// A product crate's dependency turns no test feature on; one for its tests
/// may, and so may a tool's. Cargo gives a normal dependency no kind.
#[test]
fn a_test_feature_is_turned_on_only_for_tests() {
    let on = |name: &str, kind: Option<&str>, feature: &str| {
        let model = serde_json::json!([{ "name": "model", "kind": kind, "features": [feature] }]);
        offences_of(name, &serde_json::json!({}), &model)
    };
    for kind in [None, Some("build")] {
        assert_eq!(
            on("core", kind, "fixtures"),
            ["core turns a test feature of model on for the product"]
        );
    }
    assert_eq!(on("core", None, "serde"), Vec::<String>::new());
    assert_eq!(on("core", Some("dev"), "fixtures"), Vec::<String>::new());
    assert_eq!(on("xtask", None, "fixtures"), Vec::<String>::new());
}

/// A product feature turns no test feature on, its own crate's or another's,
/// which it names after the crate, with a question mark where the crate is
/// optional; a test feature may.
#[test]
fn a_product_feature_turns_no_test_feature_on() {
    let lists = |feature: &str, turned_on: &str| {
        let features = serde_json::json!({ feature: [turned_on] });
        offences_of("core", &features, &serde_json::json!([]))
    };
    for turned_on in ["fixtures", "model/fixtures", "model?/fixtures"] {
        for feature in ["default", "serde"] {
            assert_eq!(
                lists(feature, turned_on),
                [format!(
                    "core turns the test feature {turned_on} on by its feature {feature}"
                )]
            );
        }
        assert_eq!(lists("sim", turned_on), Vec::<String>::new());
    }
    for turned_on in ["serde", "dep:model", "model/serde", "model?/serde"] {
        assert_eq!(lists("default", turned_on), Vec::<String>::new());
    }
}

/// A product crate's feature that no list has is an offence, so that a new
/// test feature is classed before anything can turn it on.
#[test]
fn a_product_crates_feature_is_classed() {
    let declares = |name: &str, feature: &str| {
        let features = serde_json::json!({ feature: [] });
        offences_of(name, &features, &serde_json::json!([]))
    };
    assert_eq!(declares("core", "rig"), Vec::<String>::new());
    assert_eq!(declares("core", "serde"), Vec::<String>::new());
    assert_eq!(declares("xtask", "bench"), Vec::<String>::new());
    assert_eq!(
        declares("core", "bench"),
        [
            "core's feature bench is in neither TEST_FEATURES nor PRODUCT_FEATURES: add it in xtask/src/tiers/features.rs"
        ]
    );
}

/// A door depends on Windows only through its live crate and what it
/// names, and no other crate depends on that live crate, another's door
/// among them.
#[test]
fn a_door_reaches_windows_only_through_its_live_crate() {
    const DOOR: &[Door] = &[
        Door {
            name: "listener",
            through: Some(READER_LIVE),
            named: &[("outpost", "a reason")],
        },
        Door {
            name: READER_LIVE,
            through: None,
            named: &[("win32", "a reason"), ("windows", "a reason")],
        },
        Door {
            name: "shell",
            through: Some(CORE_LIVE),
            named: &[],
        },
        Door {
            name: "guardian",
            through: Some(GUARDIAN_LIVE),
            named: &[],
        },
    ];
    let mut members = ALL.to_vec();
    members.extend([READER_LIVE, "shell", CORE_LIVE, "guardian", GUARDIAN_LIVE]);
    let tiers: &[(Tier, &[&str])] = &[
        (Tier::Vocabulary, &["model", "core", WORKSPACE_HACK]),
        (Tier::Logic, &["outpost-logic", "listener-logic"]),
        (
            Tier::Windows,
            &[
                "outpost",
                "listener",
                "win32",
                READER_LIVE,
                "shell",
                CORE_LIVE,
                "guardian",
                GUARDIAN_LIVE,
            ],
        ),
        (Tier::Tool, &["xtask"]),
    ];
    let tested_by = &[Tester {
        name: "outpost",
        runs: READER_LIVE,
    }];
    let kept = graph(
        &members,
        &["windows"],
        &[
            ("outpost", READER_LIVE),
            ("listener", READER_LIVE),
            ("listener", "outpost"),
            ("listener", "model"),
            (READER_LIVE, "win32"),
            (READER_LIVE, "windows"),
            ("shell", CORE_LIVE),
            (CORE_LIVE, "win32"),
            ("guardian", GUARDIAN_LIVE),
            ("guardian", "model"),
            (GUARDIAN_LIVE, "win32"),
        ],
    );
    assert_eq!(
        door_offences(&kept, tiers, DOOR, tested_by),
        Vec::<String>::new()
    );
    let broken = graph(
        &members,
        &["windows"],
        &[
            ("listener", READER_LIVE),
            ("listener", "win32"),
            ("listener", "windows"),
            ("listener", CORE_LIVE),
            ("shell", READER_LIVE),
            ("outpost", READER_LIVE),
            ("outpost", CORE_LIVE),
            ("outpost", GUARDIAN_LIVE),
            ("guardian", READER_LIVE),
            ("guardian", "win32"),
            (READER_LIVE, "win32"),
            (READER_LIVE, "outpost"),
        ],
    );
    assert_eq!(
        door_offences(&broken, tiers, DOOR, &[]),
        [
            "guardian depends on verbatim-reader-live, which only listener may",
            "guardian depends on win32: its calls into Windows go through verbatim-guardian-live",
            "listener depends on verbatim-core-live, which only shell may",
            "listener depends on win32: its calls into Windows go through verbatim-reader-live",
            "listener depends on windows: its calls into Windows go through verbatim-reader-live",
            "outpost depends on verbatim-core-live, which only shell may",
            "outpost depends on verbatim-guardian-live, which only guardian may",
            "outpost depends on verbatim-reader-live, which only listener may",
            "shell depends on verbatim-reader-live, which only listener may",
            "verbatim-reader-live depends on outpost: its calls into Windows go through the crates it names alone",
        ]
    );
    // A test tool of one crate is none of another's.
    let outposts: Vec<String> = door_offences(&broken, tiers, DOOR, tested_by)
        .into_iter()
        .filter(|offence| offence.starts_with("outpost"))
        .collect();
    assert_eq!(
        outposts,
        [
            "outpost depends on verbatim-core-live, which only shell may",
            "outpost depends on verbatim-guardian-live, which only guardian may",
        ]
    );
}

#[test]
fn every_member_is_in_one_tier_and_a_tier_names_members_alone() {
    let mut members = ALL.to_vec();
    members.retain(|name| *name != "win32");
    members.push("gui");
    let mut tiers = TEST_TIERS.to_vec();
    tiers.push((Tier::Logic, &["core"]));
    assert_eq!(
        offences(&graph(&members, &[], &[]), &tiers, TEST_ROLES),
        [
            "core is classed in more than one tier",
            "gui is in no tier: class it in xtask/src/tiers.rs",
            "win32 is classed but is no workspace member",
        ]
    );
}

#[test]
fn a_vocabulary_crate_may_reach_no_logic_crate() {
    let graph = graph(ALL, &[], &[("core", "model"), ("model", "outpost-logic")]);
    assert_eq!(
        offences(&graph, TEST_TIERS, TEST_ROLES),
        [
            "core, a vocabulary crate, reaches outpost-logic: core -> model -> outpost-logic",
            "model, a vocabulary crate, reaches outpost-logic: model -> outpost-logic",
        ]
    );
}

#[test]
fn a_logic_crate_may_reach_no_windows_crate() {
    let graph = graph(
        ALL,
        &[],
        &[("outpost-logic", "core"), ("outpost-logic", "win32")],
    );
    assert_eq!(
        offences(&graph, TEST_TIERS, TEST_ROLES),
        ["outpost-logic, a logic crate, reaches win32: outpost-logic -> win32"]
    );
}

#[test]
fn no_logic_or_vocabulary_crate_reaches_the_windows_bindings_by_any_path() {
    let graph = graph(
        ALL,
        &["chrono", "windows-core", "windows-sys", "anstream"],
        &[
            ("model", "chrono"),
            ("chrono", "windows-core"),
            ("listener-logic", "windows-sys"),
            ("core", "anstream"),
            ("anstream", "windows-sys"),
            (WORKSPACE_HACK, "windows-sys"),
        ],
    );
    assert_eq!(
        offences(&graph, TEST_TIERS, TEST_ROLES),
        [
            "listener-logic, a logic crate, reaches windows-sys through listener-logic, a workspace crate: listener-logic -> windows-sys",
            "model, a vocabulary crate, reaches windows-core: model -> chrono -> windows-core",
        ]
    );
}

#[test]
fn every_raw_windows_binding_is_named_by_its_prefix() {
    let graph = graph(
        ALL,
        &[
            "windows-link",
            "windows-targets",
            "windows_x86_64_msvc",
            "winapi",
            "windows-core",
        ],
        &[
            ("model", "windows-link"),
            ("outpost-logic", "windows-targets"),
            ("listener-logic", "windows_x86_64_msvc"),
            ("core", "winapi"),
            (WORKSPACE_HACK, "windows-link"),
        ],
    );
    assert_eq!(
        offences(&graph, TEST_TIERS, TEST_ROLES),
        [
            "core, a vocabulary crate, reaches winapi through core, a workspace crate: core -> winapi",
            "listener-logic, a logic crate, reaches windows_x86_64_msvc through listener-logic, a workspace crate: listener-logic -> windows_x86_64_msvc",
            "model, a vocabulary crate, reaches windows-link through model, a workspace crate: model -> windows-link",
            "outpost-logic, a logic crate, reaches windows-targets through outpost-logic, a workspace crate: outpost-logic -> windows-targets",
        ]
    );
}

#[test]
fn a_roles_crate_may_reach_no_other_roles() {
    let graph = graph(
        ALL,
        &[],
        &[
            ("outpost", "outpost-logic"),
            ("outpost", "win32"),
            ("listener", "outpost-logic"),
        ],
    );
    assert_eq!(
        offences(&graph, TEST_TIERS, TEST_ROLES),
        ["listener reaches another role's crate, outpost-logic: listener -> outpost-logic"]
    );
}

/// A program reaches a crate its row names by any path of normal
/// dependencies, which is told; one that only a build script uses is not in the
/// program. A name that is no member would check nothing, so it is an offence.
#[test]
fn a_program_reaches_nothing_its_row_names() {
    let never = |of, reaches| [Never { of, reaches }];
    let mut graph = graph(ALL, &[], &[("outpost", "win32"), ("win32", "core")]);
    assert_eq!(
        never_offences(&graph, &never("outpost", &["listener", "core"])),
        ["outpost must never reach core: outpost -> win32 -> core"]
    );
    let build = ("win32".to_owned(), "core".to_owned());
    graph.build_only.insert(build);
    assert_eq!(
        never_offences(&graph, &never("outpost", &["listener", "core"])),
        Vec::<String>::new()
    );
    assert_eq!(
        never_offences(&graph, &never("gone", &["core"])),
        ["NEVER names gone, which is not a workspace member"]
    );
}

/// The covered crates are the reducers, what they reach, and the
/// workspace crates their development dependencies name, with what
/// those reach; nothing a covered crate is only reached by, and not
/// the workspace-hack crate. One covered alone brings nothing it
/// reaches.
#[test]
fn the_covered_crates_are_derived_from_the_reducers_and_their_development_edges() {
    let mut graph = graph(
        &[
            "core",
            "model",
            "oracle",
            "oracle-data",
            "shell",
            "speech",
            WORKSPACE_HACK,
        ],
        &["serde"],
        &[
            ("core", "model"),
            ("core", WORKSPACE_HACK),
            ("model", "serde"),
            ("speech", "core"),
            ("shell", "core"),
            ("shell", "speech"),
            ("oracle", "oracle-data"),
        ],
    );
    graph
        .dev_edges
        .insert("core".to_owned(), vec!["oracle".to_owned()]);
    let covered: Vec<String> = covered(&graph, &["core"], &["shell"]).into_iter().collect();
    assert_eq!(covered, ["core", "model", "oracle", "oracle-data", "shell"]);
}

/// A covered crate's direct third-party dependency off the allow-list
/// is an offence, by a development edge too; one beneath an allowed
/// crate, or a crate that is not covered, is not.
#[test]
fn a_covered_crates_third_party_dependency_must_be_allowed() {
    let mut graph = graph(
        &["core", "speech"],
        &["serde", "serde_derive", "rand", "hashbrown"],
        &[
            ("core", "serde"),
            ("serde", "serde_derive"),
            ("speech", "hashbrown"),
        ],
    );
    graph
        .dev_edges
        .insert("core".to_owned(), vec!["rand".to_owned()]);
    let covered = covered(&graph, &["core"], &[]);
    assert_eq!(
        third_party_offences(&graph, &covered, &["serde"]),
        [
            "core, a crate on a reducer's path, depends on rand, which is not on the third-party allow-list: check it from its source as xtask/src/tiers.rs says before adding it"
        ]
    );
}

/// A crate that the workspace's patterns pass over is an offence in either
/// folder of crates, and a folder with no manifest is no crate.
#[test]
fn a_crate_outside_the_workspace_is_an_offence() {
    let root = verbatim_test_temp::TempFolder::new("xtask-tiers");
    let manifest = |folder: &str| root.write(&format!("{folder}/Cargo.toml"), "");
    let packages = ["crates/a", "crates/deterministic/b"]
        .map(|folder| serde_json::json!({ "id": folder, "manifest_path": manifest(folder) }));
    fs::create_dir_all(root.path().join("crates/empty")).unwrap();
    let mut metadata = serde_json::json!({
        "workspace_root": root.path(),
        "workspace_members": ["crates/a", "crates/deterministic/b"],
        "packages": packages,
    });
    assert_eq!(outside_offences(&metadata), Ok(Vec::new()));
    // A package that is not a member is outside, in the graph or not.
    metadata["workspace_members"] = serde_json::json!(["crates/a"]);
    manifest("crates/new");
    let found = outside_offences(&metadata).unwrap();
    let folders: Vec<_> = found
        .iter()
        .filter_map(|line| line.split(' ').next())
        .collect();
    assert_eq!(folders, ["crates/deterministic/b", "crates/new"]);
}
