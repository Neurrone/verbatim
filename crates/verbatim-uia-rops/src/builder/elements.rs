//! What an element is asked: its properties, its neighbours, its cache, its
//! extensions and its text pattern.
//!
//! The properties, neighbours, cache requests and extensions are ported in
//! design from NVDA's `source/UIAHandler/_remoteOps/remoteTypes/`
//! (`element.py`, `cacheRequest.py` and `extensionTarget.py`; copyright NV
//! Access Limited and contributors, GPL version 2 or later, used here under
//! GPL-3.0-or-later).

use super::kind::{Any, Array, Bool, CacheRequest, Element, Guid, Int, TextPattern, TextRange};
use super::{Builder, Reg};
use crate::instruction::Instruction;
use crate::opcode::NavigationDirection;

impl Builder {
    // Elements and cache requests.

    /// An element's current property value. With `ignore_default`, a
    /// property the element does not support reads as UIA's reserved
    /// not-supported value rather than the property's default.
    #[track_caller]
    pub fn get_property_value(
        &mut self,
        element: Reg<Element>,
        property: Reg<Int>,
        ignore_default: Reg<Bool>,
    ) -> Reg<Any> {
        self.produce(|result| Instruction::GetPropertyValue {
            result,
            target: element.id,
            property: property.id,
            ignore_default: ignore_default.id,
        })
    }

    /// An element's current value for `property`, or its default, which
    /// nothing tells from an answer of the application:
    /// [`Builder::get_property_value`] tells.
    #[track_caller]
    pub fn property_or_default(&mut self, element: Reg<Element>, property: i32) -> Reg<Any> {
        let property = self.int(property);
        let ignore_default = self.bool(false);
        self.get_property_value(element, property, ignore_default)
    }

    /// The raw-view neighbor in `direction`, or null.
    #[track_caller]
    pub fn navigate(
        &mut self,
        element: Reg<Element>,
        direction: NavigationDirection,
    ) -> Reg<Element> {
        let direction = self.int(direction.into());
        self.produce(|result| Instruction::Navigate {
            result,
            target: element.id,
            direction: direction.id,
        })
    }

    /// Adds a property to a cache request.
    #[track_caller]
    pub fn cache_request_add_property(&mut self, request: Reg<CacheRequest>, property: i32) {
        let property = self.int(property);
        self.emit(Instruction::CacheRequestAddProperty {
            target: request.id,
            property: property.id,
        });
    }

    /// Adds a pattern to a cache request.
    #[track_caller]
    pub fn cache_request_add_pattern(&mut self, request: Reg<CacheRequest>, pattern: i32) {
        let pattern = self.int(pattern);
        self.emit(Instruction::CacheRequestAddPattern {
            target: request.id,
            pattern: pattern.id,
        });
    }

    /// Fills `element`'s cache from `request`, inside the provider; the
    /// element read back from the results carries the cache.
    #[track_caller]
    pub fn populate_cache(&mut self, element: Reg<Element>, request: Reg<CacheRequest>) {
        self.emit(Instruction::PopulateCache {
            target: element.id,
            cache_request: request.id,
        });
    }

    /// A metadata value of an element's property.
    #[track_caller]
    pub fn get_metadata_value(
        &mut self,
        element: Reg<Element>,
        property: Reg<Int>,
        metadata: Reg<Int>,
    ) -> Reg<Any> {
        self.produce(|result| Instruction::GetMetadataValue {
            result,
            target: element.id,
            property: property.id,
            metadata: metadata.id,
        })
    }

    // GUIDs and extensions.

    /// The integer id registered for a GUID of `identifier_type` (UIA's
    /// `AutomationIdentifierType`).
    #[track_caller]
    pub fn lookup_id(&mut self, guid: Reg<Guid>, identifier_type: i32) -> Reg<Int> {
        self.produce(|result| Instruction::LookupId {
            result,
            guid: guid.id,
            identifier_type,
        })
    }

    /// The GUID registered for an integer id of `identifier_type`.
    #[track_caller]
    pub fn lookup_guid(&mut self, id: Reg<Int>, identifier_type: i32) -> Reg<Guid> {
        self.produce(|result| Instruction::LookupGuid {
            result,
            id: id.id,
            identifier_type,
        })
    }

    /// Calls a provider extension on `target` with `arguments`, which the
    /// extension may write.
    #[track_caller]
    pub fn call_extension<K>(
        &mut self,
        target: Reg<K>,
        extension: Reg<Guid>,
        arguments: &[Reg<Any>],
    ) {
        self.emit(Instruction::CallExtension {
            target: target.id,
            extension: extension.id,
            arguments: arguments.iter().map(|argument| argument.id).collect(),
        });
    }

    /// Whether `target` supports a provider extension.
    #[track_caller]
    pub fn is_extension_supported<K>(&mut self, target: Reg<K>, extension: Reg<Guid>) -> Reg<Bool> {
        self.produce(|result| Instruction::IsExtensionSupported {
            result,
            target: target.id,
            extension: extension.id,
        })
    }

    // Text patterns.

    /// The element's text pattern, or null when it has none. With
    /// `pattern2`, its `TextPattern2`, which also has the caret.
    #[track_caller]
    pub fn get_text_pattern(&mut self, element: Reg<Element>, pattern2: bool) -> Reg<TextPattern> {
        self.produce(|result| {
            if pattern2 {
                Instruction::GetTextPattern2 {
                    result,
                    target: element.id,
                }
            } else {
                Instruction::GetTextPattern {
                    result,
                    target: element.id,
                }
            }
        })
    }

    /// The range of `child`, an element in the text, or of the text's own
    /// element, the whole text. The instruction fails on any other element.
    #[track_caller]
    pub fn text_pattern_range_from_child(
        &mut self,
        pattern: Reg<TextPattern>,
        child: Reg<Element>,
    ) -> Reg<TextRange> {
        self.produce(|result| Instruction::TextPatternRangeFromChild {
            result,
            target: pattern.id,
            child: child.id,
        })
    }

    /// The selected ranges, an array of text ranges: one collapsed at the
    /// caret when nothing is selected, none when the text has no caret, for which
    /// Microsoft documents null.
    #[track_caller]
    pub fn text_pattern_get_selection(&mut self, pattern: Reg<TextPattern>) -> Reg<Array> {
        self.list(|result| Instruction::TextPatternGetSelection {
            result,
            target: pattern.id,
        })
    }

    /// The ranges of the text now on screen.
    #[track_caller]
    pub fn text_pattern_get_visible_ranges(&mut self, pattern: Reg<TextPattern>) -> Reg<Array> {
        self.list(|result| Instruction::TextPatternGetVisibleRanges {
            result,
            target: pattern.id,
        })
    }

    /// The range of the whole text.
    #[track_caller]
    pub fn text_pattern_get_document_range(&mut self, pattern: Reg<TextPattern>) -> Reg<TextRange> {
        self.produce(|result| Instruction::TextPatternGetDocumentRange {
            result,
            target: pattern.id,
        })
    }

    /// The caret, a collapsed range, from a `TextPattern2`; `is_active` is
    /// set to whether the text has the keyboard focus.
    #[track_caller]
    pub fn text_pattern2_get_caret_range(
        &mut self,
        pattern: Reg<TextPattern>,
        is_active: Reg<Bool>,
    ) -> Reg<TextRange> {
        self.produce(|result| Instruction::TextPattern2GetCaretRange {
            result,
            target: pattern.id,
            is_active: is_active.id,
        })
    }
}
