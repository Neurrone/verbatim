//! The attributes of a run of text, as UI Automation gives them: its style, its
//! colours, its language and its annotations.

use std::cell::Cell;
use std::mem::ManuallyDrop;

use verbatim_model::State;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Variant::{
    VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4, VT_UNKNOWN,
};
use windows::Win32::UI::Accessibility::{
    ITextRangeProvider, UIA_BackgroundColorAttributeId, UIA_BulletStyleAttributeId,
    UIA_FontSizeAttributeId, UIA_ForegroundColorAttributeId, UIA_IsReadOnlyAttributeId,
    UIA_LinkAttributeId, UIA_StrikethroughStyleAttributeId, UIA_TEXTATTRIBUTE_ID,
    UIA_UnderlineStyleAttributeId, UiaGetReservedMixedAttributeValue,
    UiaGetReservedNotSupportedValue,
};
use windows::core::Result as WinResult;
use windows_core::IUnknown;

use super::formats_of;
use super::range::TextRange;
use crate::tree::SharedTree;

/// The language every range reports: English (United States).
const EN_US: i32 = 0x0409;

/// The value of a styled attribute over the text from `start` to `end`:
/// the value of the stretch of `stretches` holding each character,
/// `default` outside them, when every character has the same; `None`,
/// mixed, when they differ. An empty range has the value at its position.
fn uniform<T: Copy + PartialEq>(
    stretches: &[(usize, usize, T)],
    default: T,
    start: usize,
    end: usize,
) -> Option<T> {
    let at = |offset: usize| {
        stretches
            .iter()
            .find(|&&(from, to, _)| from <= offset && offset < to)
            .map_or(default, |&(_, _, value)| value)
    };
    let first = at(start);
    (start..end)
        .all(|offset| at(offset) == first)
        .then_some(first)
}

/// The locale id of the text from `start` to `end`: the id of the stretch
/// of `cultures` holding each character, English outside them, when every
/// character has the same; `None`, mixed, when they differ. An empty range
/// has the id at its position.
pub(super) fn culture(cultures: &[(usize, usize, i32)], start: usize, end: usize) -> Option<i32> {
    let at = |offset: usize| {
        cultures
            .iter()
            .find(|&&(from, to, _)| from <= offset && offset < to)
            .map_or(EN_US, |&(_, _, lcid)| lcid)
    };
    let first = at(start);
    (start..end)
        .all(|offset| at(offset) == first)
        .then_some(first)
}

/// A variant holding `value`, an integer.
pub(super) fn int_variant(value: i32) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_I4,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { lVal: value },
            }),
        },
    }
}

/// A variant holding an object: one of UIA's sentinel objects, or a link's
/// target range.
pub(super) fn sentinel_variant(sentinel: IUnknown) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VT_UNKNOWN,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 {
                    punkVal: ManuallyDrop::new(Some(sentinel)),
                },
            }),
        },
    }
}

/// UIA's spelling error annotation type.
pub(super) const ANNOTATION_SPELLING_ERROR: i32 = 60001;

/// A color attribute's value over the text from `start` to `end`, `None`
/// for mixed: from each character's offset with
/// [`distinct_colors`](crate::fixture::Styles::distinct_colors), from the
/// color lists otherwise, black and white outside them; judged without
/// the range's last character with
/// [`colors_skip_last`](crate::fixture::Styles::colors_skip_last).
fn color(
    styles: &crate::fixture::Styles,
    foreground: bool,
    (start, end): (usize, usize),
) -> Option<i32> {
    let end = if styles.colors_skip_last && end > start + 1 {
        end - 1
    } else {
        end
    };
    if styles.distinct_colors {
        let offset = i32::try_from(start).unwrap_or(i32::MAX);
        let value = if foreground {
            offset
        } else {
            0x00FF_FFFF - offset
        };
        return (end <= start + 1).then_some(value);
    }
    let (stretches, default) = if foreground {
        (&styles.foregrounds, 0)
    } else {
        (&styles.backgrounds, 0x00FF_FFFF)
    };
    uniform(
        stretches.as_deref().unwrap_or_default(),
        default,
        start,
        end,
    )
}

/// The value of one of the attributes a fixture's styles give
/// (`crate::fixture::Styles`) over the text from `start` to `end`: the
/// font size, the underline, strikethrough, and bullet styles, the
/// background color, the link, and whether the node is read-only; `None` for any other attribute.
pub(super) fn styled(
    tree: &SharedTree,
    hwnd: HWND,
    index: usize,
    attribute: UIA_TEXTATTRIBUTE_ID,
    (start, end): (usize, usize),
) -> Option<WinResult<VARIANT>> {
    let styles = formats_of(tree, index).styles;
    // SAFETY: UIA's own sentinel objects, owned by the returned variant.
    let not_supported = || unsafe { UiaGetReservedNotSupportedValue() }.map(sentinel_variant);
    // SAFETY: as above.
    let mixed = || unsafe { UiaGetReservedMixedAttributeValue() }.map(sentinel_variant);
    let integer = |stretches: Option<&Vec<(usize, usize, i32)>>, default| match stretches {
        None => not_supported(),
        Some(stretches) => match uniform(stretches, default, start, end) {
            Some(value) => Ok(int_variant(value)),
            None => mixed(),
        },
    };
    // The attribute ids are the `windows` crate's constants, named as UIA
    // names them.
    #[allow(non_upper_case_globals)]
    Some(match attribute {
        UIA_FontSizeAttributeId => match uniform(&styles.font_sizes, 11.0_f64, start, end) {
            Some(size) => Ok(VARIANT::from(size)),
            None => mixed(),
        },
        UIA_UnderlineStyleAttributeId => integer(Some(&styles.underlines), 0),
        UIA_StrikethroughStyleAttributeId => integer(styles.strikethroughs.as_ref(), 0),
        UIA_BackgroundColorAttributeId
            if styles.backgrounds.is_none() && !styles.distinct_colors =>
        {
            not_supported()
        }
        UIA_ForegroundColorAttributeId | UIA_BackgroundColorAttributeId => color(
            &styles,
            attribute == UIA_ForegroundColorAttributeId,
            (start, end),
        )
        .map_or_else(mixed, |value| Ok(int_variant(value))),
        UIA_BulletStyleAttributeId => integer(styles.bullets.as_ref(), 0),
        UIA_IsReadOnlyAttributeId => {
            let guard = tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let read_only = guard.nodes[index].states.contains(State::ReadOnly);
            Ok(VARIANT::from(read_only))
        }
        UIA_LinkAttributeId => match &styles.links {
            None => not_supported(),
            Some(links) => {
                // Each character's link, by its number.
                let numbered: Vec<(usize, usize, Option<usize>)> = links
                    .iter()
                    .enumerate()
                    .map(|(number, &(from, to))| (from, to, Some(number)))
                    .collect();
                match uniform(&numbered, None, start, end) {
                    // A link's value is the range it leads to: here, the
                    // link itself.
                    Some(Some(number)) => {
                        let (from, to) = links[number];
                        let target: ITextRangeProvider = TextRange {
                            tree: tree.clone(),
                            hwnd,
                            index,
                            start: Cell::new(from),
                            end: Cell::new(to),
                            miss: None,
                        }
                        .into();
                        Ok(sentinel_variant(target.into()))
                    }
                    Some(None) => Ok(VARIANT::default()),
                    None => mixed(),
                }
            }
        },
        _ => return None,
    })
}
