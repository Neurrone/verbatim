//! The text range: its units, its moves, and UI Automation's calls on it.

use std::cell::Cell;
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HWND};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_ARRAY, VT_I4, VT_R8, VT_UNKNOWN,
};
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, ITextRangeProvider, ITextRangeProvider_Impl,
    TextPatternRangeEndpoint, TextPatternRangeEndpoint_Start, TextUnit, TextUnit_Character,
    TextUnit_Line, TextUnit_Paragraph, TextUnit_Word, UIA_AnnotationTypesAttributeId,
    UIA_CultureAttributeId, UIA_FontNameAttributeId, UIA_FontSizeAttributeId,
    UIA_FontWeightAttributeId, UIA_IsItalicAttributeId, UIA_LinkAttributeId, UIA_TEXTATTRIBUTE_ID,
    UiaGetReservedMixedAttributeValue, UiaGetReservedNotSupportedValue,
};
use windows::core::{BSTR, HRESULT, Interface, Result as WinResult};
use windows_core::{AsImpl, Error, implement};

use super::attributes::{
    ANNOTATION_SPELLING_ERROR, culture, int_variant, sentinel_variant, styled,
};
use super::{
    Miss, children, enclosing, formats_of, server_fault, spans_of, text_of, touches, within,
};
use crate::hits::{Call, Method, Node};
use crate::tree::{Fault, SharedTree};

/// `uiautomationcoreapi.h`: the operation is not valid.
const UIA_E_INVALIDOPERATION: HRESULT = HRESULT(0x8013_1509_u32.cast_signed());

/// A range of the node's text, two UTF-16 offsets.
#[implement(ITextRangeProvider, Agile = false)]
pub(super) struct TextRange {
    pub(super) node: Node,
    pub(super) hwnd: HWND,
    pub(super) start: Cell<usize>,
    pub(super) end: Cell<usize>,
    /// Set on the range a `FindText` that finds nothing answers, for a
    /// fixture whose misses answer a range (`find_misses_answer_a_range`).
    pub(super) miss: Option<Miss>,
}

/// The spans of `unit` in `text`, in order; none for an empty text.
pub(super) fn units(text: &[u16], unit: TextUnit) -> Vec<(usize, usize)> {
    let word = |code: u16| char::from_u32(u32::from(code)).is_some_and(char::is_alphanumeric);
    if unit == TextUnit_Character {
        return (0..text.len()).map(|start| (start, start + 1)).collect();
    }
    if unit == TextUnit_Word {
        let mut spans = Vec::new();
        let mut index = 0;
        while index < text.len() {
            let start = index;
            if word(text[index]) {
                while index < text.len() && word(text[index]) {
                    index += 1;
                }
                while index < text.len() && text[index] == u16::from(b' ') {
                    index += 1;
                }
            } else {
                index += 1;
            }
            spans.push((start, index));
        }
        return spans;
    }
    if unit == TextUnit_Line || unit == TextUnit_Paragraph {
        let mut spans = Vec::new();
        let mut start = 0;
        for (index, &code) in text.iter().enumerate() {
            if code == u16::from(b'\n') {
                spans.push((start, index + 1));
                start = index + 1;
            }
        }
        spans.push((start, text.len()));
        return spans;
    }
    vec![(0, text.len())]
}

/// The index of the span containing `at`: the last one at the text's end.
fn containing(spans: &[(usize, usize)], at: usize) -> usize {
    spans
        .iter()
        .position(|&(_, end)| at < end)
        .unwrap_or(spans.len().saturating_sub(1))
}

impl TextRange {
    /// Begins a call to `method`, which fails on a node that is gone, and as Windows
    /// Terminal's not-found range does, when this is one.
    fn call(&self, method: Method) -> WinResult<Call<'_>> {
        let call = self.node.call(method)?;
        match self.miss {
            None => Ok(call),
            Some(_) => Err(server_fault()),
        }
    }

    fn endpoint(&self, call: &Call<'_>, endpoint: TextPatternRangeEndpoint) -> usize {
        shown(
            call,
            if endpoint == TextPatternRangeEndpoint_Start {
                self.start.get()
            } else {
                self.end.get()
            },
        )
    }

    /// Sets `endpoint` to `at`, moving the other with it when they would
    /// cross.
    fn set_endpoint(&self, endpoint: TextPatternRangeEndpoint, at: usize) {
        if endpoint == TextPatternRangeEndpoint_Start {
            self.start.set(at);
            if self.end.get() < at {
                self.end.set(at);
            }
        } else {
            self.end.set(at);
            if self.start.get() > at {
                self.start.set(at);
            }
        }
    }
}

/// An offset in the text as it is now: one past its end is at its end.
fn shown(call: &Call<'_>, at: usize) -> usize {
    at.min(text_of(call.tree, call.index).len())
}

/// The count a move answers for having moved `moved` units: as it is, or,
/// for a fixture whose backward moves answer with a positive count, as
/// some providers do, without its sign.
fn signed(tree: &SharedTree, index: usize, moved: i32) -> i32 {
    if formats_of(tree, index).fault == Some(Fault::PositiveMoves) {
        moved.abs()
    } else {
        moved
    }
}

/// The range behind `range`, one of this module's.
fn impl_of(range: &ITextRangeProvider) -> &TextRange {
    // SAFETY: every range a client hands back to this provider is one this
    // module created, so its implementation is a `TextRange`.
    unsafe { range.as_impl() }
}

/// The offsets of the range behind `range`, failing as Windows Terminal
/// does when it is a not-found range.
fn offsets_of(range: &ITextRangeProvider) -> WinResult<(usize, usize)> {
    let other = impl_of(range);
    let call = other.node.plain_call()?;
    match other.miss {
        None => Ok((
            shown(&call, other.start.get()),
            shown(&call, other.end.get()),
        )),
        Some(Miss::Elsewhere) => Err(Error::from(E_INVALIDARG)),
        Some(Miss::Nowhere) => Err(server_fault()),
    }
}

impl ITextRangeProvider_Impl for TextRange_Impl {
    fn Clone(&self) -> WinResult<ITextRangeProvider> {
        self.node.call(Method::RangeClone)?;
        if self.miss == Some(Miss::Elsewhere) {
            return Err(server_fault());
        }
        Ok(TextRange {
            node: self.node.clone(),
            hwnd: self.hwnd,
            start: Cell::new(self.start.get()),
            end: Cell::new(self.end.get()),
            miss: self.miss,
        }
        .into())
    }
    fn Compare(
        &self,
        range: windows_core::Ref<ITextRangeProvider>,
    ) -> WinResult<windows_core::BOOL> {
        self.node.call(Method::RangeCompare)?;
        if self.miss == Some(Miss::Elsewhere) {
            return Err(server_fault());
        }
        let other = impl_of(range.as_ref().ok_or_else(Error::empty)?);
        let same = match (self.miss, other.miss) {
            (None, None) => {
                (other.start.get(), other.end.get()) == (self.start.get(), self.end.get())
            }
            (Some(Miss::Nowhere), Some(Miss::Nowhere)) => true,
            _ => false,
        };
        Ok(same.into())
    }
    fn CompareEndpoints(
        &self,
        endpoint: TextPatternRangeEndpoint,
        targetrange: windows_core::Ref<ITextRangeProvider>,
        targetendpoint: TextPatternRangeEndpoint,
    ) -> WinResult<i32> {
        let call = self.call(Method::RangeCompareEndpoints)?;
        let other = offsets_of(targetrange.as_ref().ok_or_else(Error::empty)?)?;
        let target = if targetendpoint == TextPatternRangeEndpoint_Start {
            other.0
        } else {
            other.1
        };
        let own = self.endpoint(&call, endpoint);
        let across = |at| (own < at) != (target < at);
        let formats = formats_of(call.tree, call.index);
        let ends_apart = formats.fault == Some(Fault::EndsApart)
            && endpoint != TextPatternRangeEndpoint_Start
            && other != (shown(&call, self.start.get()), shown(&call, self.end.get()));
        if ends_apart || formats.no_order_across.is_some_and(across) {
            return Err(Error::from(UIA_E_INVALIDOPERATION));
        }
        Ok(match own.cmp(&target) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        })
    }
    fn ExpandToEnclosingUnit(&self, unit: TextUnit) -> WinResult<()> {
        let call = self.call(Method::RangeExpandToEnclosingUnit)?;
        let spans = spans_of(call.tree, call.index, unit);
        let mut at = containing(&spans, self.start.get());
        if unit == TextUnit_Line && formats_of(call.tree, call.index).lines_clamp {
            // Below the last line with text, the console host's provider
            // gives that line.
            let text = text_of(call.tree, call.index);
            let written = |&(start, end): &(usize, usize)| {
                String::from_utf16_lossy(&text[start..end.min(text.len())])
                    .chars()
                    .any(|character| !character.is_whitespace())
            };
            if let Some(last) = spans.iter().rposition(written) {
                at = at.min(last);
            }
        }
        let (start, end) = spans.get(at).copied().unwrap_or((0, 0));
        self.start.set(start);
        self.end.set(end);
        Ok(())
    }
    fn FindAttribute(
        &self,
        _attributeid: UIA_TEXTATTRIBUTE_ID,
        _val: &VARIANT,
        _backward: windows_core::BOOL,
    ) -> WinResult<ITextRangeProvider> {
        self.node.plain_call()?;
        Err(Error::empty())
    }
    fn FindText(
        &self,
        text: &BSTR,
        backward: windows_core::BOOL,
        ignorecase: windows_core::BOOL,
    ) -> WinResult<ITextRangeProvider> {
        let call = self.call(Method::RangeFindText)?;
        let formats = formats_of(call.tree, call.index);
        if formats.find_text_fails || (formats.find_backward_fails && backward.as_bool()) {
            return Err(Error::from(E_FAIL));
        }
        let all = text_of(call.tree, call.index);
        let end = self.end.get().min(all.len());
        let start = self.start.get().min(end);
        let fold = |unit: u16| {
            if ignorecase.as_bool() {
                char::from_u32(u32::from(unit)).map_or(unit, |c| {
                    u16::try_from(u32::from(c.to_ascii_lowercase())).unwrap_or(unit)
                })
            } else {
                unit
            }
        };
        let needle: Vec<u16> = text.iter().copied().map(fold).collect();
        let whole: Vec<u16> = all.iter().copied().map(fold).collect();
        let haystack = &whole[start..end];
        let contains = |haystack: &[u16]| {
            !needle.is_empty() && haystack.windows(needle.len()).any(|at| at == &needle[..])
        };
        // No match: a null range, as UIA's own providers return, or, for a
        // fixture whose misses answer a range, Windows Terminal's
        // not-found range.
        let missed = || {
            if !formats.find_misses_answer_a_range {
                return Err(Error::empty());
            }
            let miss = if contains(&whole) {
                Miss::Elsewhere
            } else {
                Miss::Nowhere
            };
            Ok(TextRange {
                node: self.node.clone(),
                hwnd: self.hwnd,
                start: Cell::new(0),
                end: Cell::new(0),
                miss: Some(miss),
            }
            .into())
        };
        if needle.is_empty() || needle.len() > haystack.len() {
            return missed();
        }
        let matches = |at: &usize| haystack[*at..*at + needle.len()] == needle[..];
        let mut candidates = 0..=haystack.len() - needle.len();
        let found = if backward.as_bool() {
            candidates.rev().find(matches)
        } else {
            candidates.find(matches)
        };
        match found {
            Some(at) => Ok(TextRange {
                node: self.node.clone(),
                hwnd: self.hwnd,
                start: Cell::new(start + at),
                end: Cell::new(start + at + needle.len()),
                miss: None,
            }
            .into()),
            None => missed(),
        }
    }
    fn GetAttributeValue(&self, attributeid: UIA_TEXTATTRIBUTE_ID) -> WinResult<VARIANT> {
        let call = self.call(Method::RangeGetAttributeValue)?;
        let (start, end) = (self.start.get(), self.end.get());
        let formats = formats_of(call.tree, call.index);
        let not_supported = || {
            // SAFETY: UIA's own sentinel object, owned by the returned
            // variant.
            unsafe { UiaGetReservedNotSupportedValue() }.map(sentinel_variant)
        };
        #[allow(non_upper_case_globals)]
        match (attributeid, formats.fault) {
            (UIA_LinkAttributeId, Some(Fault::UnsignedLink)) => return Ok(VARIANT::from(7_u32)),
            (UIA_LinkAttributeId, Some(Fault::LongLink)) => return Ok(VARIANT::from(7_i64)),
            (UIA_FontSizeAttributeId, Some(Fault::SingleFontSize)) => {
                return Ok(VARIANT::from(11_f32));
            }
            _ => {}
        }
        if let Some(value) = styled(&self.node, &call, self.hwnd, attributeid, (start, end)) {
            return value;
        }
        // The attribute ids are the `windows` crate's constants, named as
        // UIA names them.
        #[allow(non_upper_case_globals)]
        Ok(match attributeid {
            UIA_CultureAttributeId => match culture(&formats.cultures, start, end) {
                Some(lcid) => int_variant(lcid),
                // SAFETY: UIA's own sentinel object, owned by the returned
                // variant.
                None => sentinel_variant(unsafe { UiaGetReservedMixedAttributeValue() }?),
            },
            UIA_AnnotationTypesAttributeId => {
                if within(&formats.spelling_errors, start, end)
                    || formats.annotations_of_a_part
                        && touches(&formats.spelling_errors, start, end)
                {
                    let spelling = ANNOTATION_SPELLING_ERROR;
                    // SAFETY: a one-element vector of plain integers, the
                    // pointer to a local the call copies.
                    let array = unsafe {
                        crate::uia::props::filled_vector(VT_I4, &[(&raw const spelling).cast()])
                    };
                    // The returned variant owns the array.
                    VARIANT {
                        Anonymous: VARIANT_0 {
                            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                                vt: VARENUM(VT_ARRAY.0 | VT_I4.0),
                                wReserved1: 0,
                                wReserved2: 0,
                                wReserved3: 0,
                                Anonymous: VARIANT_0_0_0 { parray: array },
                            }),
                        },
                    }
                } else if touches(&formats.spelling_errors, start, end) {
                    // SAFETY: UIA's own sentinel object, owned by the
                    // returned variant.
                    sentinel_variant(unsafe { UiaGetReservedMixedAttributeValue() }?)
                } else {
                    not_supported()?
                }
            }
            UIA_FontNameAttributeId => VARIANT::from(BSTR::from("Consolas")),
            UIA_FontWeightAttributeId => {
                if within(&formats.bold, start, end) {
                    int_variant(700)
                } else if touches(&formats.bold, start, end) {
                    // SAFETY: UIA's own sentinel object, owned by the
                    // returned variant.
                    sentinel_variant(unsafe { UiaGetReservedMixedAttributeValue() }?)
                } else {
                    int_variant(400)
                }
            }
            UIA_IsItalicAttributeId if formats.italic_fails => {
                return Err(Error::from(E_FAIL));
            }
            UIA_IsItalicAttributeId => {
                if within(&formats.italic, start, end) {
                    VARIANT::from(true)
                } else if touches(&formats.italic, start, end) {
                    // SAFETY: UIA's own sentinel object, owned by the
                    // returned variant.
                    sentinel_variant(unsafe { UiaGetReservedMixedAttributeValue() }?)
                } else {
                    VARIANT::from(false)
                }
            }
            _ => not_supported()?,
        })
    }
    fn GetBoundingRectangles(&self) -> WinResult<*mut SAFEARRAY> {
        let call = self.call(Method::RangeGetBoundingRectangles)?;
        // One rectangle at the range's start, in a fixed grid: each
        // character 8 pixels wide, each line 16 high, from (100, 200).
        let text = text_of(call.tree, call.index);
        let start = self.start.get().min(text.len());
        let before = &text[..start];
        let line_feed = u16::from(b'\n');
        let line = before.iter().filter(|&&code| code == line_feed).count();
        let column = before
            .iter()
            .rev()
            .take_while(|&&code| code != line_feed)
            .count();
        #[expect(
            clippy::cast_precision_loss,
            reason = "a fixture's small line and column numbers"
        )]
        let rectangle = [
            100.0 + 8.0 * column as f64,
            200.0 + 16.0 * line as f64,
            8.0,
            16.0,
        ];
        let pointers: Vec<*const std::ffi::c_void> = rectangle
            .iter()
            .map(|value| std::ptr::from_ref(value).cast())
            .collect();
        // SAFETY: pointers to doubles that outlive the call, for a `VT_R8`
        // vector, whose elements the call copies.
        Ok(unsafe { crate::uia::props::filled_vector(VT_R8, &pointers) })
    }
    fn GetEnclosingElement(&self) -> WinResult<IRawElementProviderSimple> {
        let call = self.call(Method::RangeGetEnclosingElement)?;
        let at = {
            let tree = call
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            enclosing(&tree, call.index, (self.start.get(), self.end.get()))
        };
        crate::uia::props::provider_for(call.tree.clone(), self.hwnd, at).cast()
    }
    fn GetText(&self, maxlength: i32) -> WinResult<BSTR> {
        let call = self.call(Method::RangeGetText)?;
        let text = text_of(call.tree, call.index);
        let end = self.end.get().min(text.len());
        let start = self.start.get().min(end);
        if start == end && formats_of(call.tree, call.index).empty_text_fails {
            return Err(Error::from(E_FAIL));
        }
        let mut slice = &text[start..end];
        if let Ok(max) = usize::try_from(maxlength) {
            slice = &slice[..slice.len().min(max)];
        }
        Ok(BSTR::from_wide(slice))
    }
    fn Move(&self, unit: TextUnit, count: i32) -> WinResult<i32> {
        let call = self.call(Method::RangeMove)?;
        let spans = spans_of(call.tree, call.index, unit);
        if spans.is_empty() || count == 0 {
            return Ok(0);
        }
        let collapsed = self.start.get() == self.end.get();
        let from = containing(&spans, self.start.get());
        let mut moved = 0;
        let mut at = from;
        if count > 0 {
            while moved < count && at + 1 < spans.len() {
                at += 1;
                moved += 1;
            }
        } else {
            if self.start.get() > spans[from].0 {
                // Back to the start of the unit it is in counts as one.
                moved -= 1;
            }
            while moved > count && at > 0 {
                at -= 1;
                moved -= 1;
            }
        }
        let text_end = text_of(call.tree, call.index).len();
        if collapsed
            && moved < count
            && self.start.get() < text_end
            && formats_of(call.tree, call.index).moves_to_the_end
        {
            self.start.set(text_end);
            self.end.set(text_end);
            return Ok(moved + 1);
        }
        // A collapsed range that cannot move stays where it is, as the
        // console host's and Windows Terminal's stay at the text's end
        // when moved forward from it (probed 2026-11-26).
        if collapsed && moved == 0 {
            return Ok(0);
        }
        let (start, end) = spans[at];
        self.start.set(start);
        self.end.set(if collapsed { start } else { end });
        Ok(signed(call.tree, call.index, moved))
    }
    fn MoveEndpointByUnit(
        &self,
        endpoint: TextPatternRangeEndpoint,
        unit: TextUnit,
        count: i32,
    ) -> WinResult<i32> {
        let call = self.call(Method::RangeMoveEndpointByUnit)?;
        let text = text_of(call.tree, call.index);
        let mut boundaries: Vec<usize> = spans_of(call.tree, call.index, unit)
            .iter()
            .map(|&(start, _)| start)
            .collect();
        boundaries.push(text.len());
        boundaries.dedup();
        let mut at = self.endpoint(&call, endpoint);
        let mut moved = 0;
        while moved < count {
            let Some(&next) = boundaries.iter().find(|&&boundary| boundary > at) else {
                break;
            };
            at = next;
            moved += 1;
        }
        while moved > count {
            let Some(&previous) = boundaries.iter().rev().find(|&&boundary| boundary < at) else {
                break;
            };
            at = previous;
            moved -= 1;
        }
        self.set_endpoint(endpoint, at);
        Ok(signed(call.tree, call.index, moved))
    }
    fn MoveEndpointByRange(
        &self,
        endpoint: TextPatternRangeEndpoint,
        targetrange: windows_core::Ref<ITextRangeProvider>,
        targetendpoint: TextPatternRangeEndpoint,
    ) -> WinResult<()> {
        self.call(Method::RangeMoveEndpointByRange)?;
        let other = offsets_of(targetrange.as_ref().ok_or_else(Error::empty)?)?;
        let target = if targetendpoint == TextPatternRangeEndpoint_Start {
            other.0
        } else {
            other.1
        };
        self.set_endpoint(endpoint, target);
        Ok(())
    }
    fn Select(&self) -> WinResult<()> {
        let call = self.call(Method::RangeSelect)?;
        let mut guard = call
            .tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.nodes[call.index].selection = (self.start.get(), self.end.get());
        guard.nodes[call.index].caret_at_end = false;
        Ok(())
    }
    fn AddToSelection(&self) -> WinResult<()> {
        self.node.plain_call()?;
        Err(Error::empty())
    }
    fn RemoveFromSelection(&self) -> WinResult<()> {
        self.node.plain_call()?;
        Err(Error::empty())
    }
    fn ScrollIntoView(&self, _aligntotop: windows_core::BOOL) -> WinResult<()> {
        self.node.plain_call()?;
        Ok(())
    }
    fn GetChildren(&self) -> WinResult<*mut SAFEARRAY> {
        let call = self.call(Method::RangeGetChildren)?;
        let (found, null_first) = {
            let tree = call
                .tree
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let found = children(&tree, call.index, (self.start.get(), self.end.get()));
            if found.is_empty() && tree.nodes[call.index].formats.no_children_is_null {
                return Ok(std::ptr::null_mut());
            }
            let fault = tree.nodes[call.index].formats.fault;
            (found, fault == Some(Fault::NullChild))
        };
        let array = if null_first {
            crate::uia::props::children_after_null
        } else {
            crate::uia::props::children_array
        };
        Ok(array(call.tree, self.hwnd, &found))
    }
}

/// A `VT_UNKNOWN` array of `ranges`, as `GetSelection` and `GetVisibleRanges`
/// answer, or null when it cannot be built. `SafeArrayPutElement` takes its own
/// reference.
pub(super) fn range_array(ranges: &[ITextRangeProvider]) -> *mut SAFEARRAY {
    let raw: Vec<_> = ranges
        .iter()
        .map(|range| range.as_raw().cast_const())
        .collect();
    // SAFETY: the ranges' interface pointers, for a `VT_UNKNOWN` vector.
    unsafe { crate::uia::props::filled_vector(VT_UNKNOWN, &raw) }
}
