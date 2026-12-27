//! What each part holds: the pieces of a long text, and what stands in it.

use super::*;

fn pitch(offset: i32) -> SpeechItem {
    SpeechItem::Pitch(offset)
}

/// Marks, pitch changes and characters reach the host in one `Speak`, and a sound as the
/// mark of its place, which the host never sees as a sound.
#[test]
fn a_part_holds_its_marks_pitch_changes_and_the_places_of_its_sounds() {
    let mut bench = Bench::speaking();
    let items = vec![
        mark(0),
        text("one "),
        SpeechItem::Sound(sound()),
        pitch(30),
        text("cap "),
        SpeechItem::Character('A'),
        pitch(0),
        mark(1),
    ];
    let effects = bench.say_items(1, None, items.clone());
    let mut given = items;
    given[2] = SpeechItem::Mark(IndexMark::Sound(0));
    assert_eq!(spoken(&effects), [(0, given)]);
    let effects = bench.read(
        1,
        vec![
            pcm(0, 50, 0),
            FromHost::Mark(part(0), IndexMark::Sound(0)),
            pcm(0, 50, 0),
            done(0),
        ],
    );
    let lane: Vec<Record> = effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Lane(record) => Some(record),
            _ => None,
        })
        .collect();
    let generation = part(0);
    let frames = |message| Record::Frames {
        generation,
        message,
        skip: 0,
        utterance: Some(UtteranceId(1)),
    };
    let cue = sound();
    assert_eq!(
        lane,
        [
            frames(0),
            Record::Sound {
                generation,
                utterance: UtteranceId(1),
                cue
            },
            frames(2),
            Record::Finish { generation },
            Record::Room(RoomNumber(1)),
        ]
    );
}

/// A sound with no words needs no host: its place is after what is before it.
#[test]
fn an_utterance_with_no_words_is_not_given_to_the_host() {
    let mut bench = Bench::speaking();
    bench.say(1, "one");
    bench.say_items(2, None, vec![SpeechItem::Sound(sound()), mark(0)]);
    bench.say(3, "three");
    let effects = bench.synthesized(1, 0);
    assert_eq!(words(&effects), said(2, "three"));
    let own = effects.iter().filter_map(|effect| match effect {
        Effect::Lane(
            record @ (Record::Sound { generation, .. }
            | Record::Mark { generation, .. }
            | Record::Finish { generation }),
        ) if *generation == part(1) => Some(record),
        _ => None,
    });
    assert_eq!(own.count(), 3);
}

/// The rendered text is what the host is asked to speak.
#[test]
fn a_rendered_utterance_is_spoken_as_rendered() {
    let mut bench = Bench::speaking();
    let words_said = vec![verbatim_model::UtteranceSegment::text("OK button")];
    let spelling = verbatim_config::SpellingConfig::default();
    let at = (KeySeq::new(0), TRACE);
    let handed = crate::Renderer::builtin().say(cores(1), words_said, spelling, at, None);
    let handed = handed.expect("it has words");
    let say = Say {
        handed,
        measured: None,
    };
    let effects = bench.item(ToSpeech::Say(Box::new(say)));
    assert_eq!(words(&effects), said(0, "OK button"));
}

/// A line of 100,000 characters is asked for a piece at a time, each once the
/// host has given the one before and there is room for it, and a key ends it.
#[test]
fn a_long_line_is_asked_for_a_piece_at_a_time() {
    let mut bench = Bench::speaking();
    let line = "a".repeat(100_000);
    let effects = bench.say(1, &line);
    assert_eq!(words(&effects), said(0, &line[..1_000]));
    // A minute of audio is not read all at once: a second of it is.
    let mut given = 0;
    while bench.reading.contains(&HostNumber(1)) {
        bench.read(1, vec![pcm(0, 60, 0)]);
        given += 60;
    }
    assert_eq!(given, 1_020);
    bench.all_back();
    assert_eq!(
        words(&bench.read(1, vec![done(0)])),
        said(1, &line[..1_000])
    );
    bench.started(0);
    assert_eq!(to_core(&bench.finished(0)), [], "its utterance goes on");
    bench.key(1);
    assert_eq!(bench.ends(), [(1, false)]);
    assert_eq!(words(&bench.read(1, vec![done(1)])), []);
}

/// Every piece of a long text, each played before the next is made.
fn whole(items: Vec<SpeechItem>) -> Vec<Vec<SpeechItem>> {
    let mut bench = Bench::speaking();
    let mut spoken = spoken(&bench.say_items(1, None, items));
    let mut pieces = Vec::new();
    while let Some((generation, items)) = spoken.pop() {
        pieces.push(items);
        spoken = super::spoken(&bench.synthesized(1, generation));
        bench.finished(generation);
        bench.all_back();
    }
    assert_eq!(bench.ends(), [(1, true)]);
    assert_eq!(bench.reducer.state.unreturned.records(), 0);
    pieces
}

/// A character counts as one of a piece's characters, and is given whole on
/// either side of a cut.
#[test]
fn a_character_is_given_once_whichever_side_of_a_cut_it_is_on() {
    let long = "b".repeat(1_000);
    let letter = || SpeechItem::Character('C');
    for before in [999, 1_000] {
        let items = vec![text(&long[..before]), pitch(30), letter(), text(&long)];
        let mut first = vec![text(&long[..before])];
        let mut second = vec![pitch(30)];
        let of = if before == 999 {
            &mut first
        } else {
            &mut second
        };
        if before == 999 {
            of.push(pitch(30));
        }
        of.push(letter());
        second.push(text(&long[..1_999 - before]));
        let pieces = whole(items);
        assert_eq!(pieces[..2], [first, second], "{before}");
    }
}

/// A mark, a sound or a pitch change at a cut goes with the piece after it;
/// a piece starts at the pitch in force, which the configured one needs no
/// command for; a mark inside a sentence does not end it.
#[test]
fn a_cut_falls_beside_what_is_no_text_and_keeps_the_pitch() {
    let long = "b".repeat(1_000);
    let items = vec![
        text("a"),
        pitch(30),
        text(&long[..999]),
        mark(0),
        SpeechItem::Sound(sound()),
        text(&long),
        pitch(0),
        text("c"),
    ];
    let pieces = whole(items);
    assert_eq!(
        pieces,
        [
            vec![text("a"), pitch(30), text(&long[..999])],
            vec![
                pitch(30),
                mark(0),
                SpeechItem::Mark(IndexMark::Sound(0)),
                text(&long),
            ],
            vec![pitch(30), pitch(0), text("c")],
        ]
    );
    let sentence = "This has a mark in it, here and there. ";
    let half = text(&sentence[..20]);
    let rest = text(&sentence[20..]);
    let items: Vec<SpeechItem> = (0..40)
        .flat_map(|number| [half.clone(), mark(number), rest.clone()])
        .collect();
    let pieces = whole(items);
    let first = &pieces[0];
    // 25 sentences of 39 characters.
    assert_eq!(first.len(), 75);
    assert_eq!(first[73..], [mark(24), rest]);
}
