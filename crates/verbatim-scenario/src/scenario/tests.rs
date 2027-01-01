use super::*;

const WHOLE: &str = r#"# A comment.
parity docs/parity/text.md#caret
parity docs/parity/review.md
local-only no Notepad there
fixture notepad text=words.txt
fixture text-box text="a b"
fixture explorer-folder files=folder
fixture windows-terminal
fixture folder-options
fixture web-page browser=edge page=page.html focus=Some lines
fixture application vlc playlist=a b.wav,c.wav

body
type " a"
  until caret 2

press verbatim+t verbatim+t
  until handled
hold tab 3
  then front text-box
  then close
  until focus alpha
"#;

/// A scenario that a machine may lack the program or the Windows for is in no
/// run of the whole suite.
#[test]
fn the_suite_has_no_local_only_scenario_and_none_of_an_application() {
    let in_suite = |header: &str| {
        let text = format!("{header}\nbody\npress a\n  until handled\n");
        Scenario::parse("a", &text).expect("parses").in_suite()
    };
    assert!(in_suite("fixture text-box text=a.txt"));
    assert!(!in_suite(
        "local-only a reason\nfixture text-box text=a.txt"
    ));
    assert!(!in_suite("fixture application vlc playlist=a.wav"));
    assert!(!in_suite(
        "fixture web-page browser=edge page=a.html focus=a"
    ));
}

#[test]
fn a_scenario_holds_its_header_fixtures_and_steps() {
    let scenario = Scenario::parse("whole", WHOLE).expect("parses");
    let playlist = Playlist::parse("a b.wav,c.wav").expect("two files");
    assert_eq!(playlist.files().collect::<Vec<_>>(), ["a b.wav", "c.wav"]);
    assert_eq!(
        scenario.parity,
        ["docs/parity/text.md#caret", "docs/parity/review.md"]
    );
    assert_eq!(scenario.local_only.as_deref(), Some("no Notepad there"));
    assert_eq!(
        scenario.fixtures,
        [
            Fixture::Notepad(Text::File("words.txt".to_owned())),
            Fixture::TextBox(Text::Inline("a b".to_owned())),
            Fixture::ExplorerFolder("folder".to_owned()),
            Fixture::WindowsTerminal,
            Fixture::FolderOptions,
            Fixture::WebPage {
                browser: Browser::Edge,
                page: "page.html".to_owned(),
                focus: "Some lines".to_owned(),
            },
            Fixture::Application(Application::Vlc(playlist)),
        ]
    );
    assert_eq!(
        scenario.files().collect::<Vec<_>>(),
        ["words.txt", "folder", "page.html"]
    );
    assert_eq!(
        scenario.headings(),
        [
            "step 1: type \" a\"",
            "step 2: press verbatim+t verbatim+t",
            "step 3: hold tab 3, then front text-box, then close",
        ]
    );
    assert_eq!(scenario.steps[0].until, Evidence::Caret(2));
    let Action::Press(keys) = &scenario.steps[1].action else {
        panic!("a double press");
    };
    assert_eq!(keys.len(), 2);
    assert_eq!(
        (keys[0].pressed().as_str(), keys[0].count()),
        ("insert+t", 2)
    );
    assert!(keys[0].is_gesture());
    assert!(!Keys::parse("control+v").unwrap().is_gesture());
    assert!(Keys::parse("alt+tab").unwrap().switches_windows());
    for other in ["alt+f4", "shift+alt+tab", "control+alt+tab"] {
        assert!(!Keys::parse(other).unwrap().switches_windows(), "{other}");
    }
    assert_eq!(
        scenario.steps[2].then,
        [Action::Front("text-box"), Action::Close]
    );
}

/// A Shift is pressed once what is to be paused plays, and what comes after it
/// once the pause it turned over has turned; a Shift with another key is none.
#[test]
fn what_follows_a_shift_waits_for_its_pause() {
    let after = |body: &str| -> Vec<After> {
        let text = format!("body\n{body}\n  until handled");
        let scenario = Scenario::parse("x", &text).expect("parses");
        let then = scenario.steps[0].then_after();
        then.map(|(after, _)| after).collect()
    };
    let paused = After::Paused;
    assert_eq!(
        after("press a\n  then hold shift 2\n  then press shift\n  then press b"),
        [After::Playing, paused(true), paused(false)]
    );
    assert_eq!(
        after("press shift\n  then press b\n  then press shift\n  then press b"),
        [paused(true), After::Playing, paused(true)]
    );
    assert_eq!(
        after("press shift+a\n  then press shift shift\n  then close"),
        [After::Speech, After::Speech]
    );
}

#[test]
fn a_theme_is_named_once_in_the_header_of_a_scenario_nvda_does_not_run() {
    let body = "body\npress a\n  until handled";
    let parsed = |header: &str| Scenario::parse("x", &format!("{header}\n{body}"));
    let themed = parsed("reference none r\ntheme loud-roles").expect("parses");
    assert_eq!(themed.theme.as_deref(), Some("loud-roles"));
    assert_eq!(parsed("").expect("parses").theme, None);
    let nowhere = "line 1: \"../a\" is not the name of a theme beside it";
    let alone = "NVDA has no themes, so a scenario with a theme says reference none";
    let refused = [
        ("theme a\ntheme b", "line 2: this field comes once"),
        ("theme ../a", nowhere),
        ("theme default", &nowhere.replace("../a", "default")),
        (
            "fixture windows-terminal\ntheme a",
            "line 2: fields come before fixtures",
        ),
        ("theme a", alone),
    ];
    for (header, error) in refused {
        assert_eq!(parsed(header), Err(error.to_owned()), "{header}");
    }
}

const MENU: &str = "reference none Verbatim's own menu
start body

body
start-reader
  until handled
press verbatim+v
  until handled
quit-reader
  until exit
check exit-code 0
";

#[test]
fn a_scenario_of_the_readers_start_and_exit_holds_its_fields_verbs_and_check() {
    let scenario = Scenario::parse("menu", MENU).expect("parses");
    assert_eq!(
        scenario.reference,
        Reference::None("Verbatim's own menu".to_owned())
    );
    assert_eq!(scenario.start, Start::InBody);
    assert_eq!(scenario.steps[0].action, Action::StartReader);
    assert_eq!(scenario.steps[2].action, Action::QuitReader);
    assert_eq!(scenario.steps[2].until, Evidence::Exit);
    assert_eq!(scenario.check, Some(Check::ExitCode(0)));
    // A text box the reader starts on is its one fixture.
    let boxed = MENU.replace("start body\n", "start body\nfixture text-box text=\"a\"\n");
    let boxed = Scenario::parse("menu", &boxed).expect("parses");
    assert_eq!(
        boxed.fixtures,
        [Fixture::TextBox(Text::Inline("a".to_owned()))]
    );
    let dumped = Scenario::parse("dumped", "body\npress a\n  until handled\ncheck dump");
    assert_eq!(dumped.expect("parses").check, Some(Check::Dump));
    assert_eq!(Check::Dump.to_string(), "check dump");
    let plain = Scenario::parse("plain", "body\npress a\n  until handled").expect("parses");
    assert_eq!(
        (plain.reference, plain.start, plain.check),
        (Reference::Nvda, Start::BeforeBody, None)
    );
}

#[test]
fn the_readers_own_verbs_are_refused_out_of_their_place() {
    let refused = [
        (
            "reference none r\nreference none r",
            "line 2: this field comes once",
        ),
        (
            "reference none",
            "line 1: \"none\" is not nvda or none with a reason",
        ),
        (
            "reference maybe",
            "line 1: \"maybe\" is not nvda or none with a reason",
        ),
        (
            "start later",
            "line 1: start \"later\" is not start body, once",
        ),
        (
            "body\nstart-reader\n  until handled",
            "step 1: start-reader: start-reader comes only first, in a start body scenario",
        ),
        (
            "reference none r\nstart body\nbody\npress a\n  until handled",
            "step 1: press a: a start body scenario's first step is start-reader",
        ),
        (
            "reference none r\nstart body\nbody\nstart-reader\n  until handled\nstart-reader\n  until handled",
            "step 2: start-reader: start-reader comes only first, in a start body scenario",
        ),
        (
            "reference none r\nstart body\nfixture windows-terminal\nbody\nstart-reader\n  until handled",
            "a start body scenario opens at most one fixture, a text box, the one the reader starts on",
        ),
        (
            "reference none r\nstart body\nfixture text-box text=a\nfixture windows-terminal\nbody\nstart-reader\n  until handled",
            "a start body scenario opens at most one fixture, a text box, the one the reader starts on",
        ),
        (
            "start body\nbody\nstart-reader\n  until handled",
            "NVDA's run starts NVDA before the body, so a start body scenario says reference none",
        ),
        (
            "body\nquit-reader\n  until exit",
            "step 1: quit-reader: Verbatim is quit through its own control plane, so a scenario that quits it says reference none",
        ),
        (
            "reference none r\nstart body\nbody\nstart-reader\n  until focus a",
            "step 1: start-reader: start-reader sends no input, so it ends until handled alone",
        ),
        (
            "body\npress a\n  until exit\npress b\n  until handled",
            "step 1: press a: only the last step ends until exit",
        ),
        (
            "body\npress a\n  until exit\ncheck dump",
            "step 1: press a: check dump asks the running reader for its dump, so no step ends until exit",
        ),
        (
            "body\npress a\n  until handled\ncheck toggled a",
            "line 4: \"toggled a\" is no fact the runner checks",
        ),
        (
            "body\npress a\n  until handled\ncheck exit-code 0\npress b",
            "line 5: nothing comes after the check",
        ),
    ];
    for (text, error) in refused {
        assert_eq!(Scenario::parse("x", text), Err(error.to_owned()), "{text}");
    }
}

#[test]
fn a_caret_keys_step_in_a_text_waits_for_the_caret() {
    let text = |body: &str| format!("fixture text-box text=\"a\"\n\nbody\n{body}");
    assert_eq!(
        Scenario::parse("x", &text("press control+end\n  until handled")),
        Err("step 1: press control+end: a caret key's step waits until caret, the agent's evidence, not until handled".to_owned())
    );
    assert!(Scenario::parse("x", &text("hold shift+uparrow 3\n  until handled")).is_err());
    for allowed in [
        // Waits for its caret.
        "press control+end\n  until caret 1",
        // Not a caret key, or not alone.
        "press numpad5\n  until handled",
        "press verbatim+downarrow\n  until handled",
        "press alt+downarrow\n  until handled",
        "press verbatim+downarrow\n  then press downarrow\n  until handled",
    ] {
        assert!(Scenario::parse("x", &text(allowed)).is_ok(), "{allowed}");
    }
    // Another window in front, or the reader's own in a start body
    // scenario.
    let explorer = "fixture explorer-folder files=items\n\nbody\npress downarrow\n  until handled";
    assert!(Scenario::parse("x", explorer).is_ok());
    let menu = "reference none its own menu\nstart body\nfixture text-box text=\"a\"\n\nbody\nstart-reader\n  until handled\npress downarrow\n  until handled";
    assert!(Scenario::parse("x", menu).is_ok());
}

#[test]
fn every_evidence_reads_back_as_it_is_written() {
    for line in [
        "caret 3",
        "focus Items View",
        "last-line ready> echo a",
        "saved speech.synth_settings.espeak.rate 95",
        "handled",
        "exit",
    ] {
        let evidence = Evidence::parse(line).expect("parses");
        assert_eq!(evidence.to_string(), line);
    }
}

#[test]
fn what_is_no_valid_scenario_is_refused() {
    let refused = [
        ("press a", "line 1: no field is named \"press\""),
        ("", "there is no body step"),
        ("body\npress a", "line 2: the step has no until"),
        (
            "body\npress a\nuntil handled",
            "line 2: the step has no until",
        ),
        (
            "body\npress f13x\n  until handled",
            "line 2: \"f13x\" is no key's name",
        ),
        (
            "fixture windows-terminal\nparity x",
            "line 2: fields come before fixtures",
        ),
        (
            "fixture notepad",
            "line 1: \"notepad\" is no fixture with its argument",
        ),
        (
            "fixture web-page page=a.html",
            "line 1: \"web-page page=a.html\" is not web-page browser=<browser> page=<file> focus=<name>, the name of what the page gives the focus",
        ),
        (
            "fixture web-page page=a.html focus=a",
            "line 1: \"web-page page=a.html focus=a\" is not web-page browser=<browser> page=<file> focus=<name>, the name of what the page gives the focus",
        ),
        (
            "fixture web-page browser=chrome page=a.html focus=a",
            "line 1: \"chrome\" is no browser a web-page opens in; today there is edge",
        ),
        (
            "fixture application vlc playlist=a.wav,",
            "line 1: \"vlc playlist=a.wav,\" is not vlc playlist=<file>,<file>, the one application today",
        ),
        (
            "fixture web-page browser=firefox page=a.html focus=a",
            "line 1: \"firefox\" is no browser a web-page opens in; today there is edge",
        ),
        (
            "local-only a\nlocal-only b",
            "line 2: this field comes once",
        ),
        ("body\nclose x", "line 2: \"close x\" is no step"),
        (
            "body\nhold shift+tab 3",
            "line 2: \"shift+tab 3\" is not one key and how often it repeats",
        ),
        (
            "body\nhold tab 1",
            "line 2: \"tab 1\" is not one key and how often it repeats",
        ),
        (
            "body\nfront notepad",
            "line 2: no fixture opens \"notepad\"",
        ),
        (
            "body\npress a\n  and press b",
            "line 3: this is no then or until",
        ),
        (
            "fixture windows-terminal\nfixture windows-terminal",
            "line 2: this fixture comes once",
        ),
        (
            "fixture windows-terminal\nfixture notepad text=a.txt\nbody\nclose\n  until handled",
            "step 1: close: Notepad may show another of its tabs as one closes, and the reader would say that",
        ),
        (
            "body\npress a\n  until soon",
            "line 3: \"soon\" is no evidence",
        ),
        (
            "body\npress a\n  until caret +1",
            "line 3: \"+1\" is not a caret offset",
        ),
    ];
    for (text, error) in refused {
        assert_eq!(Scenario::parse("x", text), Err(error.to_owned()), "{text}");
    }
}

/// A reload step reads back as it is written, its rules are among the
/// scenario's files, and what follows it waits for nothing; each place it
/// may not be in is refused.
#[test]
fn a_reload_is_the_first_action_of_a_step_in_a_scenario_of_verbatim_alone() {
    const HEAD: &str = "reference none a reload\nfixture notepad text=a.txt\nbody\n";
    const RELOAD: &str = "reload new.toml as Some App";
    let scenario = Scenario::parse(
        "x",
        &format!("{HEAD}{RELOAD}\n  then press downarrow\n  until caret 1"),
    )
    .expect("parses");
    assert_eq!(
        scenario.headings(),
        ["step 1: reload new.toml as Some App, then press downarrow"]
    );
    let then: Vec<After> = scenario.steps[0]
        .then_after()
        .map(|(after, _)| after)
        .collect();
    assert_eq!(then, [After::AtOnce]);
    assert_eq!(scenario.files().collect::<Vec<_>>(), ["a.txt", "new.toml"]);
    let refused = [
        (
            format!("{HEAD}reload new.toml as ..\\x\n  until handled"),
            "line 4: \"new.toml as ..\\\\x\" is not <file> as <module>".to_owned(),
        ),
        (
            format!("{HEAD}{RELOAD}\n  until caret 1"),
            format!(
                "step 1: {RELOAD}: a reload sends no input, so it ends until handled unless more is done meanwhile"
            ),
        ),
        (
            format!("{HEAD}press downarrow\n  then {RELOAD}\n  until caret 1"),
            format!("step 1: press downarrow, then {RELOAD}: a reload is a step's first action"),
        ),
        (
            format!("fixture notepad text=a.txt\nbody\n{RELOAD}\n  until handled"),
            format!(
                "step 1: {RELOAD}: NVDA has none of Verbatim's rules, so a reload's scenario says reference none"
            ),
        ),
    ];
    for (text, why) in refused {
        assert_eq!(Scenario::parse("x", &text), Err(why));
    }
}

/// A fault step holds its fault and reads back as it is written; each
/// of its places that could not restart Core and speak a fixture's
/// focus is refused.
#[test]
fn a_fault_is_a_step_of_its_own_in_a_scenario_of_verbatim_alone() {
    const HEAD: &str = "reference none a restart\nfixture notepad text=a.txt\nbody\n";
    let scenario =
        Scenario::parse("x", &format!("{HEAD}fault panic-hook\n  until handled")).expect("parses");
    assert_eq!(
        scenario.steps[0].action,
        Action::Fault(Fault::Core(CoreFault::PanicHook))
    );
    assert_eq!(scenario.headings(), ["step 1: fault panic-hook"]);
    for &fault in Fault::ALL {
        let written = format!("fault {}", fault.word());
        assert_eq!(
            Action::parse(&written, &[]).map(|action| action.to_string()),
            Ok(written)
        );
    }
    let refused = [
        (
            format!("{HEAD}fault panic"),
            "line 4: \"panic\" is no fault",
        ),
        (
            format!("{HEAD}fault crash\n  until focus Text editor"),
            "step 1: fault crash: a fault sends no input, so it ends until handled alone",
        ),
        (
            format!("{HEAD}fault crash\n  then press a\n  until handled"),
            "step 1: fault crash, then press a: a fault sends no input, so it ends until handled alone",
        ),
        (
            format!("{HEAD}press a\n  then fault crash\n  until handled"),
            "step 1: press a, then fault crash: a fault is a step's only action",
        ),
        (
            "fixture notepad text=a.txt\nbody\nfault hang\n  until handled".to_owned(),
            "step 1: fault hang: NVDA has no counterpart of Verbatim's own processes, so a fault's scenario says reference none",
        ),
        (
            "reference none a restart\nbody\nfault hang\n  until handled".to_owned(),
            "step 1: fault hang: a fault's scenario starts the reader before the body and opens a fixture, whose focus is spoken again",
        ),
        // The restart's generations count one launch: a fault's scenario
        // neither starts nor quits the reader in its body.
        (
            "reference none a restart\nstart body\nfixture text-box text=a\nbody\nstart-reader\n  until handled\nfault hang\n  until handled".to_owned(),
            "step 2: fault hang: a fault's scenario starts the reader before the body and opens a fixture, whose focus is spoken again",
        ),
        (
            format!("{HEAD}fault hang\n  until handled\nquit-reader\n  until exit"),
            "step 2: quit-reader: a fault's scenario does not quit the reader",
        ),
    ];
    for (text, error) in refused {
        assert_eq!(Scenario::parse("x", &text), Err(error.to_owned()), "{text}");
    }
}

/// An unheard step holds what it does, crashes the listener and so keeps a
/// fault's places; its own act moves the front and the caret as the act alone
/// would; and it ends on what the agent reads, since no reader hears it.
#[test]
fn an_unheard_step_is_a_crash_of_the_listener_that_ends_on_the_agents_evidence() {
    const HEAD: &str =
        "reference none a crash\nfixture notepad text=a.txt\nfixture text-box text=b\nbody\n";
    const FOLDER: &str = "reference none a crash\nfixture text-box text=b\nfixture explorer-folder files=items\nbody\n";
    let written = "unheard front notepad\n  until focus Text editor";
    let scenario = Scenario::parse("x", &format!("{HEAD}{written}")).expect("parses");
    let front = Action::Front("notepad");
    assert_eq!(scenario.steps[0].action, Action::Unheard(Box::new(front)));
    assert_eq!(scenario.headings(), ["step 1: unheard front notepad"]);
    let unheard = "no reader hears an unheard step, so it ends alone, on the agent's evidence";
    let refused = [
        (
            format!("{HEAD}unheard type \"a\"\n  until caret 1"),
            "line 5: \"type \\\"a\\\"\" is not a front or a press".to_owned(),
        ),
        (
            format!("{HEAD}unheard press end\n  until handled"),
            "step 1: unheard press end: a caret key's step waits until caret, the agent's evidence, not until handled".to_owned(),
        ),
        (
            format!("{HEAD}unheard press tab\n  until handled"),
            format!("step 1: unheard press tab: {unheard}"),
        ),
        (
            format!("{HEAD}unheard press end\n  then press home\n  until caret 0"),
            format!("step 1: unheard press end, then press home: {unheard}"),
        ),
        (
            format!("{HEAD}{written}\nclose\n  until focus b"),
            "step 2: close: Notepad may show another of its tabs as one closes, and the reader would say that".to_owned(),
        ),
        (
            format!("{FOLDER}unheard front text-box\n  until caret 0\npress end\n  until handled"),
            "step 2: press end: a caret key's step waits until caret, the agent's evidence, not until handled".to_owned(),
        ),
        (
            format!("{HEAD}press a\n  then unheard press end\n  until caret 1"),
            "step 1: press a, then unheard press end: a fault is a step's only action".to_owned(),
        ),
        (
            "fixture text-box text=b\nbody\nunheard press end\n  until caret 1".to_owned(),
            "step 1: unheard press end: NVDA has no counterpart of Verbatim's own processes, so a fault's scenario says reference none".to_owned(),
        ),
    ];
    for (text, error) in refused {
        assert_eq!(Scenario::parse("x", &text), Err(error), "{text}");
    }
}

/// A hang is a step of its own in the text box's program, which a later step
/// ends; keys sent meanwhile wait for no caret, since nothing answers.
#[test]
fn a_hang_is_the_text_boxs_and_recovers() {
    const HEAD: &str = "fixture text-box text=b\nfixture notepad text=a.txt\nbody\n";
    let alone = format!("reference none its listener\n{HEAD}");
    let whole = "hang text-box\n  until caret 0\npress downarrow\n  until handled\nrecover text-box\n  until handled";
    let scenario = Scenario::parse("x", &format!("{alone}{whole}")).expect("parses");
    assert_eq!(scenario.steps[0].action, Action::Hang("text-box"));
    assert_eq!(scenario.headings()[2], "step 3: recover text-box");
    let keys = format!(
        "{alone}hang text-box\n  then press end\n  until caret 0\nrecover text-box\n  until handled"
    );
    let scenario = Scenario::parse("x", &keys).expect("parses");
    let then: Vec<_> = scenario.steps[0]
        .then_after()
        .map(|(after, _)| after)
        .collect();
    assert_eq!(then, [After::AtOnce]);
    let only = "only the text box hangs, until a later step's recover";
    let refused = [
        (
            "hang text-box\n  until caret 0",
            "the text box hangs and never recovers".to_owned(),
        ),
        (
            "hang notepad\n  until caret 0",
            format!("step 1: hang notepad: {only}"),
        ),
        (
            "recover text-box\n  until handled",
            format!("step 1: recover text-box: {only}"),
        ),
        (
            "hang text-box\n  until handled",
            "step 1: hang text-box: a hang waits until caret before the program hangs, and its recover until handled"
                .to_owned(),
        ),
        (
            "hang text-box\n  until caret 0\nrecover text-box\n  until last-line x",
            "step 2: recover text-box: a hang waits until caret before the program hangs, and its recover until handled"
                .to_owned(),
        ),
        (
            "hang text-box\n  until caret 0\nrecover text-box\n  until exit",
            "step 2: recover text-box: a hang waits until caret before the program hangs, and its recover until handled"
                .to_owned(),
        ),
    ];
    for (steps, why) in refused {
        let error = Scenario::parse("x", &format!("{alone}{steps}")).expect_err(steps);
        assert_eq!(error, why, "{steps}");
    }
    let error = Scenario::parse("x", &format!("{HEAD}{whole}")).expect_err("NVDA runs it");
    assert!(
        error.ends_with("so its scenario says reference none"),
        "{error}"
    );
}

/// A save is Verbatim's own to tell of: NVDA has none as a setting changes, and
/// it is no evidence of the caret or of what no reader heard.
#[test]
fn a_step_until_saved_is_verbatims_alone() {
    const HEAD: &str = "fixture text-box text=a\nbody\n";
    const SAVED: &str = "until saved speech.synth_settings.espeak.rate 95";
    let ring = format!("press verbatim+control+uparrow\n  {SAVED}");
    let alone = format!("reference none the settings file\n{HEAD}");
    let scenario = Scenario::parse("x", &format!("{alone}{ring}")).expect("parses");
    assert_eq!(format!("until {}", scenario.steps[0].until), SAVED);
    for (text, why) in [
        (
            format!("{HEAD}{ring}"),
            "step 1: press verbatim+control+uparrow: NVDA saves no setting as it changes, so a scenario with a step until saved says reference none",
        ),
        (
            format!("{alone}press end\n  {SAVED}"),
            "step 1: press end: a caret key's step waits until caret, the agent's evidence, not until saved speech.synth_settings.espeak.rate 95",
        ),
        (
            format!("{alone}unheard front text-box\n  {SAVED}"),
            "step 1: unheard front text-box: no reader hears an unheard step, so it ends alone, on the agent's evidence",
        ),
    ] {
        assert_eq!(Scenario::parse("x", &text), Err(why.to_owned()), "{text}");
    }
}

/// Space in File Explorer Options only meets a control known by name.
#[test]
fn space_in_folder_options_follows_a_focus_waited_for() {
    const HEAD: &str = "fixture folder-options\nbody\npress tab\n  until ";
    let space = "press space\n  until handled";
    let twice = format!("{HEAD}focus A box\n{space}\n{space}");
    Scenario::parse("x", &twice).expect("parses");
    let error = Scenario::parse("x", &format!("{HEAD}handled\n{space}")).expect_err("unknown");
    assert_eq!(
        error,
        "step 2: press space: Space and Enter in File Explorer Options come after a step until focus"
    );
}

/// A setting is named as the settings file has it, once, and NVDA has it too in
/// a scenario it runs.
#[test]
fn a_setting_is_one_of_the_files_and_of_nvdas_where_nvda_runs() {
    const DESCRIBES: &str = "setting reader.delayed_character_descriptions true";
    let parsed = |head: &str| {
        let body = "fixture text-box text=a\nbody\npress end\n  until caret 1";
        Scenario::parse("x", &format!("{head}\n{body}"))
    };
    let head = format!("{DESCRIBES}\nsetting audio.sound_volume 40");
    let scenario = parsed(&head).expect("parses");
    let shown: Vec<_> = scenario.settings.iter().map(Saved::to_string).collect();
    assert_eq!(
        shown,
        [
            "reader.delayed_character_descriptions true",
            "audio.sound_volume 40"
        ]
    );
    let alone = "setting reader.terminal_full_lines 3";
    parsed(&format!("reference none terminals\n{alone}")).expect("parses");
    for (head, why) in [
        (
            "setting reader.descriptions true",
            "line 1: reader.descriptions is no setting of the settings file",
        ),
        (
            "setting reader.delayed_character_descriptions 1",
            "line 1: reader.delayed_character_descriptions 1: invalid type: integer `1`, expected a boolean",
        ),
        (
            "setting theme.id loud",
            "line 1: a theme is named by the field theme",
        ),
        (
            &format!("{DESCRIBES}\n{DESCRIBES}"),
            "line 2: this setting comes once",
        ),
        (
            alone,
            "NVDA has no setting that is Verbatim's reader.terminal_full_lines, so its scenario says reference none",
        ),
    ] {
        assert_eq!(parsed(head), Err(why.to_owned()), "{head}");
    }
}

/// The settings file a reader finds is its run's own, or one nothing writes over.
#[test]
fn a_settings_file_is_a_runs_own_or_unwritable() {
    const NONE: &str = "reference none Verbatim's file\n";
    const UNWRITABLE: &str = "settings-file unwritable";
    let parsed = |head: &str| {
        let body = "body\ntype a\n  until handled";
        Scenario::parse("x", &format!("{head}\n{body}"))
    };
    let of = |head: &str| parsed(head).expect("parses").settings_file;
    let set = format!("{NONE}{UNWRITABLE}\nsetting audio.sound_volume 40");
    assert_eq!(of(&set), SettingsFile::Unwritable);
    assert_eq!(of(NONE), SettingsFile::Own);
    for (head, why) in [
        (
            format!("{NONE}settings-file missing"),
            "line 2: \"missing\" is not unwritable",
        ),
        (
            format!("{NONE}{UNWRITABLE}\n{UNWRITABLE}"),
            "line 3: this field comes once",
        ),
        (
            UNWRITABLE.to_owned(),
            "NVDA has a settings file of its own, so a scenario with a settings-file says reference none",
        ),
    ] {
        assert_eq!(parsed(&head), Err(why.to_owned()), "{head}");
    }
}

/// A window that no fixture opened is named by its program and its title, so that a
/// step never takes whatever is in front. It waits by itself, for no speech, and what
/// comes after it for none either.
#[test]
fn an_awaited_window_is_named_by_its_program_and_title() {
    let parsed = |step: &str| {
        let text = format!(
            "fixture text-box text=\"a\"\nbody\npress windows\n  then {step}\n  then type n\n  until handled"
        );
        Scenario::parse("x", &text)
    };
    let search = parsed("await-front SearchHost.exe Search").expect("parses");
    let step = &search.steps[0];
    assert_eq!(
        step.words(),
        "press windows, then await-front SearchHost.exe Search, then type n"
    );
    let after: Vec<After> = step.then_after().map(|(after, _)| after).collect();
    assert_eq!(after, [After::AtOnce, After::AtOnce]);
    let Action::AwaitFront(window) = &step.then[0] else {
        panic!("no await-front: {step:?}");
    };
    assert!(window.is("searchhost.exe", "Search - all"));
    assert!(!window.is("explorer.exe", "Search"));
    assert!(!window.is("SearchHost.exe", "Start"));
    for named in [
        "SearchHost.exe",
        "SearchHost.exe \"\"",
        "SearchHost.exe \" \"",
        "* Search",
        "*.exe Search",
        ".exe Search",
        "SearchHost Search",
    ] {
        let refused = parsed(&format!("await-front {named}"));
        assert!(refused.is_err(), "{named}: {refused:?}");
    }
}

/// A key held from one step to a later one comes up again in the scenario.
#[test]
fn a_key_that_goes_down_comes_up() {
    let parsed = |head: &str, steps: &[&str]| {
        let steps = steps
            .iter()
            .map(|step| format!("{step}\n  until handled\n"));
        let text = format!("{head}\nbody\n{}", steps.collect::<String>());
        Scenario::parse("x", &text)
    };
    let of = |steps: &[&str]| parsed("fixture text-box text=\"a\"", steps);
    let held = of(&["key-down alt", "press tab", "press tab", "key-up alt"]);
    let held = held.expect("parses");
    assert_eq!(held.headings()[3], "step 4: key-up alt");
    let keys: Vec<usize> = held.steps.iter().map(|step| step.action.keys()).collect();
    assert_eq!(keys, [1, 1, 1, 0]);
    let refused: [(&[&str], &str); 8] = [
        (&["key-down alt+tab"], "line 3: \"alt+tab\" is not one key"),
        (&["key-down alt"], "alt is down and never comes up"),
        (&["key-up alt"], "step 1: key-up alt: this key is not down"),
        (
            &["key-down alt", "key-up shift"],
            "step 2: key-up shift: this key is not down",
        ),
        (
            &["key-down alt", "key-down alt"],
            "step 2: key-down alt: this key is down already",
        ),
        (
            &["key-down alt", "press alt+tab"],
            "step 2: press alt+tab: this presses a key that is down",
        ),
        (
            &["key-down windows", "type \"l\"", "key-up windows"],
            "step 2: type l: this types while a key is down",
        ),
        (
            &["key-down tab", "hold tab 2"],
            "step 2: hold tab 2: this presses a key that is down",
        ),
    ];
    for (steps, why) in refused {
        assert_eq!(of(steps), Err(why.to_owned()), "{steps:?}");
    }
    let nowhere = parsed("reference none a trial", &["key-down alt", "key-up alt"]);
    assert_eq!(
        nowhere,
        Err("step 1: key-down alt: a key is held down in a scenario that starts the reader before the body and opens a fixture".to_owned())
    );
}
