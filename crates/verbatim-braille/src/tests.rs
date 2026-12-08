use super::*;

fn contracted() -> Translation {
    // A many-to-one contraction followed by a two-cell expansion.
    Translation::new(vec![1, 2, 3], vec![0, 3, 3], vec![0, 0, 0, 1], Some(1)).unwrap()
}

#[test]
fn routing_uses_both_maps_and_rejects_stale_pages() {
    let mut buffer = DisplayBuffer::new(2).unwrap();
    buffer.show(contracted()).unwrap();
    let first = buffer.frame(0xc0);
    assert_eq!(first.cells, [1, 0xc2]);
    assert_eq!(buffer.route(first.generation, 0), Some(0));
    assert_eq!(buffer.route(first.generation, 1), Some(3));
    assert!(buffer.pan(true).unwrap());
    let second = buffer.frame(0);
    assert_eq!(second.cells, [3, 0]);
    assert_eq!(second.cursor, None);
    assert_eq!(buffer.route(first.generation, 0), None);
    assert_eq!(buffer.route(second.generation, 0), Some(3));
    assert_eq!(buffer.route(second.generation, 1), None);
    assert_eq!(buffer.route(second.generation, 2), None);
    assert!(!buffer.pan(true).unwrap());
    assert_eq!(buffer.frame(0), second);
    assert!(buffer.pan(false).unwrap());
    assert_eq!(buffer.frame(0).cells, [1, 2]);
    assert!(!buffer.pan(false).unwrap());
}

#[test]
fn replacement_and_blink_have_different_generation_rules() {
    let mut buffer = DisplayBuffer::new(4).unwrap();
    buffer.show(contracted()).unwrap();
    let first = buffer.frame(0);
    assert_eq!(buffer.frame(0xc0).generation, first.generation);
    assert_eq!(buffer.frame(0).cells, [1, 2, 3, 0]);
    buffer.show(contracted()).unwrap();
    assert_eq!(buffer.route(first.generation, 1), None);
}

#[test]
fn end_caret_gets_a_routable_blank_on_its_own_page() {
    let mut buffer = DisplayBuffer::new(2).unwrap();
    buffer
        .show(Translation::new(vec![1, 3], vec![0, 1], vec![0, 1], Some(2)).unwrap())
        .unwrap();
    let frame = buffer.frame(0xc0);
    assert_eq!(frame.cells, [0xc0, 0]);
    assert_eq!(frame.cursor, Some(0));
    assert_eq!(buffer.route(frame.generation, 0), Some(2));
    assert_eq!(buffer.route(frame.generation, 1), None);
    assert!(!buffer.pan(true).unwrap());
    assert!(buffer.pan(false).unwrap());
    assert!(buffer.pan(true).unwrap());
}

#[test]
fn empty_text_can_show_a_caret_without_making_padding_routable() {
    let mut buffer = DisplayBuffer::new(4).unwrap();
    buffer
        .show(Translation::new(vec![], vec![], vec![], Some(0)).unwrap())
        .unwrap();
    let frame = buffer.frame(0x80);
    assert_eq!(frame.cells, [0x80, 0, 0, 0]);
    assert_eq!(buffer.route(frame.generation, 0), Some(0));
    assert_eq!(buffer.route(frame.generation, 1), None);
}

#[test]
fn invalid_shapes_are_rejected() {
    assert!(DisplayBuffer::new(0).is_err());
    assert!(DisplayBuffer::new(4097).is_err());
    assert!(Translation::new(vec![1], vec![], vec![0], None).is_err());
    assert!(Translation::new(vec![1], vec![1], vec![0], None).is_err());
    assert!(Translation::new(vec![1], vec![0], vec![2], None).is_err());
    assert!(Translation::new(vec![1], vec![0], vec![0], Some(2)).is_err());
}

#[test]
fn rust_translation_preserves_contractions_indicators_and_non_bmp_maps() {
    let translator = RustLouis::from_table_source(
        "space \\s 0\nlowercase a 1\nlowercase b 12\nlowercase t 2345\nlowercase h 125\nlowercase e 15\nbase uppercase A a\ncapsletter 6\nword the 2346\nletter 😀 12345678\n",
    ).unwrap();
    let translated = translator.translate("A😀 the", Some(1)).unwrap();
    assert_eq!(translated.cells(), [0x20, 1, 0xff, 0, 0x2e]);
    assert_eq!(translated.cell_to_text(), [0, 0, 1, 2, 3]);
    assert_eq!(translated.text_to_cell(), [0, 2, 3, 4, 4, 4]);
    assert_eq!(translated.cursor(), Some(2));
    assert_eq!(
        translator.back_translate(translated.cells()).unwrap(),
        "A😀 the"
    );
    assert!(translator.translate("a\0", None).is_err());
    assert!(translator.translate("a", Some(2)).is_err());
}

#[test]
fn deleted_source_positions_may_address_the_end_of_the_cells() {
    let translator = RustLouis::from_table_source("letter x 1346\nnoback pass2 @1346 ?\n").unwrap();
    let translated = translator.translate("x", Some(1)).unwrap();
    assert_eq!(translated.cells(), []);
    assert_eq!(translated.cell_to_text(), []);
    assert_eq!(translated.text_to_cell(), [0]);
    assert_eq!(translated.cursor(), Some(0));
}
