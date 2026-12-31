//! UIA's text pattern over a fixture node's `text`:
//! `ITextProvider2` and `ITextRangeProvider`, so a client reads, moves
//! through, and selects scripted text cross-process as it does a real
//! application's.
//!
//! A range is two UTF-16 offsets into the node's text, read afresh on every
//! call. Units are simple and fixed: a character is one code unit; a word
//! is a run of letters and digits with the spaces after it, or one other
//! character; a line ends after its line feed, and a text ending in a line
//! feed has an empty last line, as an editor shows one; a paragraph is a
//! line; a stretch of the format unit ends wherever a spelling error or a
//! bold stretch of the fixture starts or ends; the page is the fixture's
//! `page_lines` lines, or the whole text without it, and the document is
//! the whole text.
//! Moving by a unit lands on a unit's start and never goes past the last
//! unit, so a client sees the text's ends. The caret is the selection's
//! start, as the edit controls report it, or its end where the command that set it
//! says so, and moves by the commands `caret` and `select` and by a client's
//! `Select` alone. The language is English
//! (`en-US`) outside the fixture's `cultures` stretches and theirs within
//! them, mixed over a range that holds more than one; the annotation types
//! are the spelling error type for a range within the fixture's spelling
//! errors, mixed for a range holding both misspelled and other text, and
//! unsupported for a range with no spelling error, as Windows 11 Notepad
//! reports them; the font is Consolas, black outside the fixture's
//! `foregrounds` stretches, 11 point outside the fixture's
//! `font_sizes` stretches, italic within the fixture's `italic` stretches
//! (which the format unit does not end at, so a stretch of it holding
//! italic and upright text reads as mixed), underlined as its `underlines`
//! stretches say and not otherwise, its weight 700 in the fixture's bold
//! stretches, 400 elsewhere, and mixed across both. Strikethrough, the
//! background color, bullets, and links are supported only by a fixture
//! that lists their stretches (`crate::fixture::Styles`), and are
//! otherwise unsupported, as every other text attribute is. A fixture can
//! give every character colors of its own (`distinct_colors`), a terminal
//! colour read's worst case, and answer colors over a range from all its
//! characters but the last (`colors_skip_last`), as both terminals do. A
//! fixture can
//! make the `IsItalic` read fail (`italic_fails`), as a provider that fails
//! an attribute read, its `GetText` on an empty range fail
//! (`empty_text_fails`), as a provider that fails an empty read, its
//! `FindText` fail (`find_text_fails`), as Windows Terminal's has, or fail only when it searches backward
//! (`find_backward_fails`), its `FindText` answer a search that finds
//! nothing with a range rather than null (`find_misses_answer_a_range`),
//! as Windows Terminal's does: when the text is elsewhere in the document,
//! a range every call on which fails with `RPC_E_SERVERFAULT` and every
//! call given which fails with `E_INVALIDARG`, `Compare` answering false;
//! when it is nowhere, one range that clones and that `Compare` finds equal
//! to every other such range, every other call on or given it failing with
//! `RPC_E_SERVERFAULT` (seen in Windows Terminal 1.24.12741, 2026-11-21),
//! its expansion to a line below the last line with text
//! give that line (`lines_clamp`), as the console host's does, and a point moved
//! forward from its last unit go to its end and answer that it moved
//! (`moves_to_the_end`), as Microsoft Edge's and Notepad's do.
//!
//! The nodes below the text's that have a `span` are elements in the text,
//! with the order and the edges seen in Microsoft Edge 159.0.4402.78 over a
//! page of two paragraphs with links and a picture and a nested list
//! between them (2026-12-25, the matrix's `page.json`):
//!
//! - A range's enclosing element is the deepest whose span holds it, the
//!   text's own node when none does. Where plain text meets a control, the
//!   edge they share is the control's: a range ending where a link starts is
//!   in the paragraph around both, and an empty range at either edge of the
//!   link is in the link. Where two controls meet at an empty range, the
//!   earlier has it, which was not tried in Edge.
//! - A range's children are the enclosing element's own, those that touch
//!   the range: one it starts or ends inside, and one it only meets at an
//!   edge. Plain text and a node out of the control view, such as Edge's
//!   paragraph, are left out, so a range over two paragraphs does not answer
//!   the links in them.
//! - The range of a child is its span, and of the text's own element the
//!   whole text. Any other element fails, with `E_INVALIDARG`, as the
//!   interface documents it; that was not tried in Edge.
//!
//! The children are in the fixture's order, whatever their spans say. A fixture
//! can have an element whose range fails (`range_fails`), and one that is the
//! first of its own children (`lists_itself`), as NVDA allows for. A text can
//! answer null for the children of a range with none (`no_children_is_null`), as
//! WPF's does (dotnet/wpf, `TextRangeAdaptor.cs`, `TextRangeGetChildren`), where
//! Microsoft documents an empty array. One can fail to compare a place before an
//! offset with one at or after it (`no_order_across`), with
//! `UIA_E_INVALIDOPERATION`, as Microsoft Edge does of a selection held of its
//! address bar while the text there changes (seen in Edge 159, 2026-12-31). A test
//! can have a text give one answer at fault ([`crate::tree::Fault`]).
//!
//! Every provider method that does anything begins with a hit ([`crate::hits`]),
//! so a test can slow or hold it.

#![allow(
    clippy::inline_always,
    clippy::ref_as_ptr,
    clippy::used_underscore_binding
)]

mod attributes;
mod range;

use std::cell::Cell;

use verbatim_model::Role;
use windows::Win32::Foundation::{E_INVALIDARG, HWND, RPC_E_SERVERFAULT};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VT_UNKNOWN;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, ITextProvider, ITextProvider_Impl, ITextProvider2,
    ITextProvider2_Impl, ITextRangeProvider, SupportedTextSelection, SupportedTextSelection_None,
    SupportedTextSelection_Single, TextUnit, TextUnit_Format, TextUnit_Line, TextUnit_Page,
    UiaPoint,
};
use windows::core::Result as WinResult;
use windows_core::{Error, IUnknown, implement};

use crate::hits::{self, Method};
use crate::tree::{Fault, Formats, SharedTree, Tree};

use range::{TextRange, range_array, units};

/// The text pattern of the node at `index`.
#[implement(ITextProvider2, ITextProvider, Agile = false)]
pub(super) struct TextProvider {
    pub(super) tree: SharedTree,
    pub(super) hwnd: HWND,
    pub(super) index: usize,
}

impl TextProvider {
    fn range(&self, start: usize, end: usize) -> ITextRangeProvider {
        TextRange {
            tree: self.tree.clone(),
            hwnd: self.hwnd,
            index: self.index,
            start: Cell::new(start),
            end: Cell::new(end),
            miss: None,
        }
        .into()
    }

    fn selection(&self) -> (usize, usize) {
        let guard = self
            .tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.nodes[self.index].selection
    }

    /// Whether `TextPattern2`'s caret is the selection's end
    /// (`caret <id> <start> <end> end`).
    fn caret_at_end(&self) -> bool {
        let guard = self
            .tree
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.nodes[self.index].caret_at_end
    }
}

impl ITextProvider_Impl for TextProvider_Impl {
    fn GetSelection(&self) -> WinResult<*mut SAFEARRAY> {
        hits::hit(Method::TextGetSelection);
        let formats = formats_of(&self.tree, self.index);
        if formats.fault == Some(Fault::NullSelection) {
            return Ok(std::ptr::null_mut());
        }
        if formats.no_selection {
            // SAFETY: an empty `VT_UNKNOWN` vector.
            return Ok(unsafe { super::props::filled_vector(VT_UNKNOWN, &[]) });
        }
        let (start, end) = self.selection();
        Ok(range_array(&[self.range(start, end)]))
    }
    fn GetVisibleRanges(&self) -> WinResult<*mut SAFEARRAY> {
        hits::hit(Method::TextGetVisibleRanges);
        let fault = formats_of(&self.tree, self.index).fault;
        if fault == Some(Fault::NullVisibleRanges) {
            return Ok(std::ptr::null_mut());
        }
        let length = text_of(&self.tree, self.index).len();
        if fault == Some(Fault::ShownInPart) {
            let end = length.saturating_sub(1);
            let ends = [self.range(1, 2), self.range(end.saturating_sub(1), end)];
            return Ok(range_array(&ends));
        }
        Ok(range_array(&[self.range(0, length)]))
    }
    fn RangeFromChild(
        &self,
        child: windows_core::Ref<IRawElementProviderSimple>,
    ) -> WinResult<ITextRangeProvider> {
        hits::hit(Method::TextRangeFromChild);
        let child = child.as_ref().ok_or_else(|| Error::from(E_INVALIDARG))?;
        let child = super::props::index_of(child)?;
        if child == self.index {
            let length = text_of(&self.tree, self.index).len();
            return Ok(self.range(0, length));
        }
        super::props::alive(&self.tree, child)?;
        if formats_of(&self.tree, child).range_fails {
            return Err(windows::Win32::Foundation::E_FAIL.into());
        }
        let (start, end) =
            span_in(&self.tree, self.index, child).ok_or_else(|| Error::from(E_INVALIDARG))?;
        Ok(self.range(start, end))
    }
    fn RangeFromPoint(&self, _point: &UiaPoint) -> WinResult<ITextRangeProvider> {
        Err(Error::empty())
    }
    fn DocumentRange(&self) -> WinResult<ITextRangeProvider> {
        hits::hit(Method::TextDocumentRange);
        let length = text_of(&self.tree, self.index).len();
        Ok(self.range(0, length))
    }
    fn SupportedTextSelection(&self) -> WinResult<SupportedTextSelection> {
        hits::hit(Method::TextSupportedTextSelection);
        super::props::alive(&self.tree, self.index)?;
        match formats_of(&self.tree, self.index).text_selection {
            crate::fixture::TextSelection::Fails => Err(windows::Win32::Foundation::E_FAIL.into()),
            crate::fixture::TextSelection::None => Ok(SupportedTextSelection_None),
            crate::fixture::TextSelection::Single => Ok(SupportedTextSelection_Single),
        }
    }
}

impl ITextProvider2_Impl for TextProvider_Impl {
    fn RangeFromAnnotation(
        &self,
        _annotation: windows_core::Ref<IRawElementProviderSimple>,
    ) -> WinResult<ITextRangeProvider> {
        Err(Error::empty())
    }
    fn GetCaretRange(&self, isactive: *mut windows_core::BOOL) -> WinResult<ITextRangeProvider> {
        hits::hit(Method::TextGetCaretRange);
        if !isactive.is_null() {
            // SAFETY: a non-null out-parameter the caller provides.
            unsafe { *isactive = true.into() };
        }
        let (start, end) = self.selection();
        let caret = if self.caret_at_end() { end } else { start };
        Ok(self.range(caret, caret))
    }
}

/// Which of Windows Terminal's not-found ranges a range stands in for
/// (`find_misses_answer_a_range`; the module's documentation).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Miss {
    /// The text is elsewhere in the document: every call on the range
    /// fails with `RPC_E_SERVERFAULT`, and a call on another range given
    /// it fails with `E_INVALIDARG`, but `Compare` answers false.
    Elsewhere,
    /// The text is nowhere in the document: the range clones, and
    /// `Compare` finds it equal to every other such range, but every
    /// other call on it, or given it, fails with `RPC_E_SERVERFAULT`.
    Nowhere,
}

/// Windows Terminal's failure for a call on, or given, its not-found
/// range.
fn server_fault() -> Error {
    Error::from(RPC_E_SERVERFAULT)
}

/// The node's text now.
fn text_of(tree: &SharedTree, index: usize) -> Vec<u16> {
    tree.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .nodes[index]
        .text
        .clone()
        .unwrap_or_default()
}

/// The node's formatting now.
fn formats_of(tree: &SharedTree, index: usize) -> Formats {
    tree.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .nodes[index]
        .formats
        .clone()
}

/// Where node `child` lies in the text of node `index`, if it is an
/// element in it.
fn span_in(tree: &SharedTree, index: usize, child: usize) -> Option<(usize, usize)> {
    let guard = tree
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let node = &guard.nodes[child];
    let mut above = node.parent;
    // The nearest node above it with a text has it.
    while let Some(parent) = above.filter(|&parent| guard.nodes[parent].text.is_none()) {
        above = guard.nodes[parent].parent;
    }
    node.span.filter(|_| above == Some(index))
}

/// Whether node `index` is plain text, not a control, in a text's elements.
fn plain(tree: &Tree, index: usize) -> bool {
    tree.nodes[index].role == Role::StaticText
}

/// The deepest element in the text of node `index` that holds the range
/// from `start` to `end`: node `index` itself when none in it does. Plain
/// text does not hold a range that meets a control at either edge, since
/// the shared edge is the control's.
fn enclosing(tree: &Tree, index: usize, (start, end): (usize, usize)) -> usize {
    let mut at = index;
    loop {
        let children = &tree.nodes[at].children;
        let holding = |child: usize| {
            tree.nodes[child]
                .span
                .is_some_and(|(from, to)| from <= start && end <= to)
        };
        let meets_a_control = || {
            children.iter().any(|&child| {
                !plain(tree, child)
                    && tree.nodes[child]
                        .span
                        .is_some_and(|(from, to)| from == end || to == start)
            })
        };
        let control = children
            .iter()
            .copied()
            .find(|&child| !plain(tree, child) && holding(child));
        let deeper = control.or_else(|| {
            children
                .iter()
                .copied()
                .find(|&child| plain(tree, child) && holding(child))
                .filter(|_| !meets_a_control())
        });
        match deeper {
            Some(deeper) => at = deeper,
            None => return at,
        }
    }
}

/// The children of the range from `start` to `end` of the text of node
/// `index`: those of its enclosing element that touch it, but plain text
/// and nodes out of the control view.
fn children(tree: &Tree, index: usize, (start, end): (usize, usize)) -> Vec<usize> {
    let within = enclosing(tree, index, (start, end));
    let holder = &tree.nodes[within];
    let touching = holder.children.iter().copied().filter(|&child| {
        let node = &tree.nodes[child];
        node.control
            && !plain(tree, child)
            && node
                .span
                .is_some_and(|(from, to)| from <= end && start <= to)
    });
    let itself = holder.formats.lists_itself.then_some(within);
    itself.into_iter().chain(touching).collect()
}

/// The spans of `unit` in the node's text: the format unit's from its
/// formatting, any other unit's from the text alone.
fn spans_of(tree: &SharedTree, index: usize, unit: TextUnit) -> Vec<(usize, usize)> {
    let text = text_of(tree, index);
    if unit == TextUnit_Page
        && let Some(lines) = formats_of(tree, index).page_lines
    {
        // Pages of `lines` lines each, the last perhaps shorter.
        return units(&text, TextUnit_Line)
            .chunks(lines.max(1))
            .map(|page| (page[0].0, page[page.len() - 1].1))
            .collect();
    }
    if unit != TextUnit_Format {
        return units(&text, unit);
    }
    let formats = formats_of(tree, index);
    let styles = &formats.styles;
    let mut boundaries = vec![0, text.len()];
    let stretches = formats
        .spelling_errors
        .iter()
        .chain(&formats.bold)
        .copied()
        .chain(
            styles
                .font_sizes
                .iter()
                .map(|&(start, end, _)| (start, end)),
        )
        .chain(
            styles
                .underlines
                .iter()
                .map(|&(start, end, _)| (start, end)),
        )
        .chain(
            [
                &styles.strikethroughs,
                &styles.backgrounds,
                &styles.foregrounds,
                &styles.bullets,
            ]
            .into_iter()
            .flatten()
            .flatten()
            .map(|&(start, end, _)| (start, end)),
        )
        .chain(styles.links.iter().flatten().copied());
    for (start, end) in stretches {
        boundaries.push(start.min(text.len()));
        boundaries.push(end.min(text.len()));
    }
    boundaries.sort_unstable();
    boundaries.dedup();
    if text.is_empty() {
        return Vec::new();
    }
    boundaries
        .windows(2)
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

/// Whether a stretch from `start` to `end` touches any of `stretches`; an
/// empty one, whether one contains its position.
fn touches(stretches: &[(usize, usize)], start: usize, end: usize) -> bool {
    stretches.iter().any(|&(from, to)| {
        if start == end {
            from <= start && start < to
        } else {
            from < end && start < to
        }
    })
}

/// Whether every character from `start` to `end` lies in `stretches`; an
/// empty stretch, whether one contains its position.
fn within(stretches: &[(usize, usize)], start: usize, end: usize) -> bool {
    if start == end {
        return touches(stretches, start, end);
    }
    (start..end).all(|at| touches(stretches, at, at))
}

/// Whether the provider at `index` serves the text pattern: it has text.
pub(super) fn has_text(tree: &SharedTree, index: usize) -> bool {
    tree.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .nodes[index]
        .text
        .is_some()
}

/// The text pattern's interface pointer for `GetPatternProvider`.
pub(super) fn provider(tree: &SharedTree, hwnd: HWND, index: usize) -> IUnknown {
    let provider: ITextProvider2 = TextProvider {
        tree: tree.clone(),
        hwnd,
        index,
    }
    .into();
    provider.into()
}
