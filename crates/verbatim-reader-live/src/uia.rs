//! UI Automation's calls and its event registrations.

use std::convert::Infallible;

use verbatim_log::{self as log, Category};
use verbatim_model::WindowHandle;
use verbatim_reader_rules::platform::Opens;
use verbatim_recording::raw::{Raw, RawAnswer};
use verbatim_recording::recorder::Recorder;
use verbatim_recording::utf16::Utf16;
use verbatim_uia::text::{TextPatternExt, TextRangeExt};
use verbatim_uia::{ById, ByIdExt, CachedRead, Held, InMta, Subscription};
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::api::program::{Header, ProgramAnswer, ProgramFailure, Shapes};
use verbatim_windows_calls::api::uia::{
    CachedFailure, ConditionValue, ElementsOr, Endpoint, Probe, TextUnit, TreeStep, UiaAttributeId,
    UiaPropertyId,
};
use verbatim_windows_calls::api::{
    Handled, Route, TreeScope, UiaApi, UiaCacheApi, UiaCallback, UiaEventApi, UiaSink,
};
use verbatim_windows_calls::failure::Call;
use windows::Win32::System::Variant::{VARIANT, VT_UNKNOWN};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationElementArray, IUIAutomationTextRange, NotificationKind,
    NotificationProcessing, StructureChangeType, TextUnit as UiaUnit, TextUnit_Character,
    TextUnit_Document, TextUnit_Format, TextUnit_Line, TextUnit_Page, TextUnit_Paragraph,
    TextUnit_Word, TreeScope as UiaTreeScope, TreeScope_Element, TreeScope_Subtree, UIA_EVENT_ID,
    UIA_PROPERTY_ID, UIA_TEXTATTRIBUTE_ID,
};
use windows::core::Interface;

use crate::{
    CallbackCalls, Condition, Element, Live, Pattern, Range, Request, Walker, code, failed, logged,
    program,
};

// A worker's or the registration thread's proof opens an element there.
impl Opens<Element> for MayBlock {}

pub(super) const fn unit(unit: TextUnit) -> UiaUnit {
    match unit {
        TextUnit::Character => TextUnit_Character,
        TextUnit::Format => TextUnit_Format,
        TextUnit::Word => TextUnit_Word,
        TextUnit::Line => TextUnit_Line,
        TextUnit::Paragraph => TextUnit_Paragraph,
        TextUnit::Page => TextUnit_Page,
        TextUnit::Document => TextUnit_Document,
    }
}

/// A condition's value as the `VARIANT` UI Automation takes.
pub(super) fn variant(value: &ConditionValue) -> VARIANT {
    match value {
        ConditionValue::Bool(value) => VARIANT::from(*value),
        ConditionValue::I4(value) => VARIANT::from(*value),
        ConditionValue::R8(value) => VARIANT::from(value.value()),
        ConditionValue::Text(text) => VARIANT::from(windows::core::BSTR::from_wide(text.units())),
    }
}

/// The elements an element array's or an element's `VARIANT` names, each
/// read with its failure kept; any other value raw.
pub(super) fn named(read: &VARIANT) -> Call<Option<Vec<IUIAutomationElement>>> {
    let verbatim_uia::Variant::Unknown(unknown) = verbatim_uia::Variant::of(read) else {
        return Ok(None);
    };
    if let Ok(array) = unknown.cast::<IUIAutomationElementArray>() {
        return verbatim_uia::elements_read(&array).map(Some);
    }
    Ok(unknown
        .cast::<IUIAutomationElement>()
        .ok()
        .map(|element| vec![element]))
}

impl Live {
    /// The elements a property's value names, or the value raw.
    fn elements_or(&self, read: &VARIANT) -> Call<ElementsOr<Element>> {
        Ok(match named(read)? {
            Some(named) => ElementsOr::Elements(
                named
                    .into_iter()
                    .map(|element| self.element(ById::delivered(element, &[])))
                    .collect(),
            ),
            None => ElementsOr::Value(verbatim_uia::raw_variant(read)),
        })
    }
}

/// `element`'s cached `property`, on the thread that opened it.
fn cached(
    element: &ById,
    property: UiaPropertyId,
    ignore_default: bool,
) -> Result<Raw, CachedFailure> {
    if ignore_default {
        held(element, property).map(|read| match read {
            Held::Value(value) => verbatim_uia::raw_variant(&value),
            Held::NotSupported => not_supported(),
        })
    } else {
        let read = element.cached_or_default(property.0);
        read.map(|value| verbatim_uia::raw_variant(&value))
            .map_err(|why| unread(&why))
    }
}

fn held(element: &ById, property: UiaPropertyId) -> Result<Held, CachedFailure> {
    element.cached(property.0).map_err(|why| unread(&why))
}

fn unread(why: &CachedRead) -> CachedFailure {
    match why {
        CachedRead::Failed(error) => CachedFailure::Failed(failed(*error)),
        CachedRead::NotRequested => CachedFailure::NotRequested,
    }
}

/// UI Automation's "not supported" sentinel, as `raw_variant` reads it.
fn not_supported() -> Raw {
    Raw::Variant(Box::new(RawAnswer {
        vt: VT_UNKNOWN.0,
        v: Raw::NotSupported,
    }))
}

/// Both live APIs' reads of an element's cache are [`cached`].
macro_rules! cache_api {
    ($($live:ty),*) => {
        $(
            impl UiaCacheApi for $live {
                fn cached(
                    &mut self,
                    element: &Element,
                    property: &UiaPropertyId,
                    ignore_default: &bool,
                ) -> Result<Result<Raw, CachedFailure>, Infallible> {
                    Ok(cached(self.opened(element), *property, *ignore_default))
                }
            }
        )*
    };
}

cache_api!(Live, CallbackCalls);

impl UiaApi for Live {
    fn cache_request(
        &mut self,
        properties: &Vec<UiaPropertyId>,
    ) -> Result<Result<Request, i32>, Infallible> {
        let ids: Vec<i32> = properties.iter().map(|property| property.0).collect();
        code(self.uia.id_request(&ids).map(Request))
    }

    fn focused(&mut self, request: &Request) -> Result<Result<Element, i32>, Infallible> {
        code(
            self.uia
                .focused_by(&request.0)
                .map(|found| self.element(found)),
        )
    }

    fn root_element(&mut self, request: &Request) -> Result<Result<Element, i32>, Infallible> {
        code(
            self.uia
                .root_element_by(&request.0)
                .map(|root| self.element(root)),
        )
    }

    fn remove_all_event_handlers(&mut self) -> Result<Result<(), i32>, Infallible> {
        code(self.uia.remove_all_event_handlers())
    }

    fn element_from_handle(
        &mut self,
        window: &WindowHandle,
        request: &Request,
    ) -> Result<Result<Element, i32>, Infallible> {
        let found = self.uia.window_element_by(isize::from(*window), &request.0);
        code(found.map(|found| self.element(found)))
    }

    fn refill(
        &mut self,
        element: &Element,
        request: &Request,
    ) -> Result<Result<Element, i32>, Infallible> {
        let built = request.0.fill(self.opened(element).element());
        code(built.map(|built| self.element(built)))
    }

    fn current(
        &mut self,
        element: &Element,
        property: &UiaPropertyId,
        ignore_default: &bool,
    ) -> Result<Result<Raw, i32>, Infallible> {
        let read = self
            .opened(element)
            .element()
            .current_value(property.0, *ignore_default);
        code(read.map(|read| verbatim_uia::raw_variant(&read)))
    }

    fn current_elements(
        &mut self,
        element: &Element,
        property: &UiaPropertyId,
    ) -> Result<Result<ElementsOr<Element>, i32>, Infallible> {
        let read = self
            .opened(element)
            .element()
            .current_value(property.0, false);
        code(read.and_then(|read| self.elements_or(&read)))
    }

    fn cached_elements(
        &mut self,
        element: &Element,
        property: &UiaPropertyId,
    ) -> Result<Result<ElementsOr<Element>, CachedFailure>, Infallible> {
        let read = held(self.opened(element), *property);
        Ok(read.and_then(|read| match read {
            Held::Value(read) => self
                .elements_or(&read)
                .map_err(|error| CachedFailure::Failed(failed(error))),
            Held::NotSupported => Ok(ElementsOr::Value(not_supported())),
        }))
    }

    fn runtime_id(&mut self, element: &Element) -> Result<Result<Vec<i32>, i32>, Infallible> {
        code(verbatim_uia::runtime_id(self.opened(element).element()))
    }

    fn compare_elements(
        &mut self,
        one: &Element,
        other: &Element,
    ) -> Result<Result<bool, i32>, Infallible> {
        let (one, other) = (self.opened(one).element(), self.opened(other).element());
        code(self.uia.compare_elements(one, other))
    }

    fn raw_view_walker(&mut self) -> Result<Result<Walker, i32>, Infallible> {
        code(self.uia.raw_view_walker().map(Walker))
    }

    fn control_view_walker(&mut self) -> Result<Result<Walker, i32>, Infallible> {
        code(self.uia.control_view_walker().map(Walker))
    }

    fn raw_condition(&mut self) -> Result<Result<Condition, i32>, Infallible> {
        code(self.uia.raw_condition().map(Condition))
    }

    fn control_condition(&mut self) -> Result<Result<Condition, i32>, Infallible> {
        code(self.uia.control_condition().map(Condition))
    }

    fn property_condition(
        &mut self,
        property: &UiaPropertyId,
        value: &ConditionValue,
    ) -> Result<Result<Condition, i32>, Infallible> {
        let value = variant(value);
        code(
            self.uia
                .property_condition(UIA_PROPERTY_ID(property.0), &value)
                .map(Condition),
        )
    }

    fn not_condition(
        &mut self,
        condition: &Condition,
    ) -> Result<Result<Condition, i32>, Infallible> {
        code(self.uia.not_condition(&condition.0).map(Condition))
    }

    fn tree_walker(&mut self, condition: &Condition) -> Result<Result<Walker, i32>, Infallible> {
        code(self.uia.walker(&condition.0).map(Walker))
    }

    fn walk(
        &mut self,
        walker: &Walker,
        from: &Element,
        to: &TreeStep,
        request: &Request,
    ) -> Result<Result<Option<Element>, i32>, Infallible> {
        let stepped = request.0.walk(&walker.0, self.opened(from).element(), *to);
        code(stepped.map(|found| found.map(|found| self.element(found))))
    }

    fn element_children(
        &mut self,
        element: &Element,
        view: &Condition,
        request: &Request,
    ) -> Result<Result<Vec<Element>, i32>, Infallible> {
        let children = request.0.children(self.opened(element).element(), &view.0);
        code(children.map(|all| all.into_iter().map(|child| self.element(child)).collect()))
    }

    fn text_pattern(
        &mut self,
        element: &Element,
    ) -> Result<Result<Option<Pattern>, i32>, Infallible> {
        let found = verbatim_uia::text::text_pattern(self.opened(element).element());
        code(found.map(|found| found.map(Pattern)))
    }

    fn supported_selection(&mut self, pattern: &Pattern) -> Result<Result<i32, i32>, Infallible> {
        code(pattern.0.supported_selection())
    }

    fn document_range(&mut self, pattern: &Pattern) -> Result<Result<Range, i32>, Infallible> {
        code(pattern.0.document_range().map(Range))
    }

    fn selection(&mut self, pattern: &Pattern) -> Result<Result<Vec<Range>, i32>, Infallible> {
        code(
            pattern
                .0
                .selection()
                .map(|ranges| ranges.into_iter().map(Range).collect()),
        )
    }

    fn visible_ranges(&mut self, pattern: &Pattern) -> Result<Result<Vec<Range>, i32>, Infallible> {
        let ranges = pattern.0.visible_ranges();
        code(ranges.map(|ranges| ranges.into_iter().map(Range).collect()))
    }

    fn range_from_child(
        &mut self,
        pattern: &Pattern,
        child: &Element,
    ) -> Result<Result<Option<Range>, i32>, Infallible> {
        let found = pattern.0.range_from_child(self.opened(child).element());
        code(found.map(|found| found.map(Range)))
    }

    fn children_in_range(
        &mut self,
        range: &Range,
    ) -> Result<Result<Vec<Element>, i32>, Infallible> {
        let children = verbatim_uia::children_in_range(&range.0);
        code(children.map(|children| {
            let children = children.into_iter();
            let children = children.map(|child| ById::delivered(child, &[]));
            children.map(|child| self.element(child)).collect()
        }))
    }

    fn enclosing_element(
        &mut self,
        range: &Range,
        request: &Request,
    ) -> Result<Result<Option<Element>, i32>, Infallible> {
        let enclosing = request.0.enclosing_element(&range.0);
        code(enclosing.map(|found| found.map(|found| self.element(found))))
    }

    fn text(&mut self, range: &Range, most: &i32) -> Result<Result<Utf16, i32>, Infallible> {
        code(range.0.text(*most).map(Utf16::new))
    }

    fn compare_endpoints(
        &mut self,
        range: &Range,
        at: &Endpoint,
        other: &Range,
        other_end: &Endpoint,
    ) -> Result<Result<i32, i32>, Infallible> {
        code(range.0.compare_endpoints(*at, &other.0, *other_end))
    }

    fn clone_range(&mut self, range: &Range) -> Result<Result<Range, i32>, Infallible> {
        code(range.0.clone_range().map(Range))
    }

    fn expand_to_enclosing_unit(
        &mut self,
        range: &Range,
        to: &TextUnit,
    ) -> Result<Result<(), i32>, Infallible> {
        code(range.0.expand(unit(*to)))
    }

    fn move_by(
        &mut self,
        range: &Range,
        by: &TextUnit,
        count: &i32,
    ) -> Result<Result<i32, i32>, Infallible> {
        code(range.0.move_by(unit(*by), *count))
    }

    fn move_endpoint_by_unit(
        &mut self,
        range: &Range,
        at: &Endpoint,
        by: &TextUnit,
        count: &i32,
    ) -> Result<Result<i32, i32>, Infallible> {
        code(range.0.move_endpoint_by_unit(*at, unit(*by), *count))
    }

    fn move_endpoint_by_range(
        &mut self,
        range: &Range,
        at: &Endpoint,
        other: &Range,
        other_end: &Endpoint,
    ) -> Result<Result<(), i32>, Infallible> {
        code(range.0.move_endpoint_to(*at, &other.0, *other_end))
    }

    fn attribute_value(
        &mut self,
        range: &Range,
        attribute: &UiaAttributeId,
    ) -> Result<Result<Raw, i32>, Infallible> {
        let read = range.0.attribute(UIA_TEXTATTRIBUTE_ID(attribute.0));
        code(read.map(|read| verbatim_uia::raw_variant(&read)))
    }

    fn attribute_values(
        &mut self,
        range: &Range,
        attributes: &Vec<UiaAttributeId>,
    ) -> Result<Result<Vec<Raw>, i32>, Infallible> {
        let ids: Vec<_> = attributes
            .iter()
            .map(|attribute| UIA_TEXTATTRIBUTE_ID(attribute.0))
            .collect();
        let read = range.0.attributes(&ids);
        code(read.map(|read| read.iter().map(verbatim_uia::raw_variant).collect()))
    }

    fn select(&mut self, range: &Range) -> Result<Result<(), i32>, Infallible> {
        code(range.0.select())
    }

    fn set_focus(&mut self, element: &Element) -> Result<Result<(), i32>, Infallible> {
        code(self.opened(element).element().set_focus())
    }

    fn locale_name(&mut self, locale: &u32) -> Result<Option<Utf16>, Infallible> {
        let name = verbatim_uia::text::locale_name(*locale);
        Ok(name.map(|name| Utf16::from(name.as_str())))
    }

    fn provider_probe(&mut self, window: &WindowHandle) -> Result<Probe, Infallible> {
        Ok(verbatim_uia::raw_probe_parts(isize::from(*window)))
    }

    fn run(
        &mut self,
        element: &Element,
        ranges: &Vec<Range>,
        shapes: &Shapes,
    ) -> Result<Result<ProgramAnswer<Range, Element>, ProgramFailure>, Infallible> {
        let ranges: Vec<IUIAutomationTextRange> =
            ranges.iter().map(|range| range.0.clone()).collect();
        let element = self.opened(element).element();
        let held = |element| self.element(element);
        Ok(program::run(
            &self.programs,
            element,
            &ranges,
            shapes,
            &held,
        ))
    }

    fn headers(
        &mut self,
        headers: &Vec<Element>,
        properties: &Vec<UiaPropertyId>,
    ) -> Result<Result<Vec<Header<Element>>, ProgramFailure>, Infallible> {
        let headers: Vec<_> = (headers.iter())
            .map(|header| self.opened(header).element().clone())
            .collect();
        let held = |element| self.element(element);
        let programs = &self.header_programs;
        Ok(program::headers(programs, &headers, properties, &held))
    }
}

/// An event handler group.
#[derive(Debug)]
pub struct Group(verbatim_uia::HandlerGroup);

/// A focus handler registered on the client.
#[derive(Debug)]
pub struct Focus(verbatim_uia::FocusHandle);

/// A handler's invocation made a callback of the API's: its sender, which UI
/// Automation filled by `ids`, made an element of this callback thread, in
/// the apartment; none when the thread cannot join it, which is logged.
fn arrived(
    raw: &IUIAutomationElement,
    ids: &[i32],
    recorder: &'static Recorder,
    callback: impl FnOnce(Element) -> UiaCallback<Element>,
) -> Option<UiaCallback<Element>> {
    match Mta::join_in_callback(recorder) {
        Ok(mta) => Some(callback(Element(InMta::new(
            &mta,
            ById::delivered(raw.clone(), ids),
        )))),
        Err(error) => {
            log::defect!(Category::Uia, %error,
                "a UI Automation callback's thread could not join the apartment; its event is dropped");
            None
        }
    }
}

/// The library's subscription for what `handled` names, each invocation
/// made a callback and handed to `sink`.
fn subscription(
    handled: &Handled,
    ids: &[i32],
    sink: UiaSink<Element>,
    recorder: &'static Recorder,
) -> Subscription {
    let ids: std::sync::Arc<[i32]> = ids.into();
    match handled {
        Handled::Event { event, .. } => {
            let event = *event;
            Subscription::Event {
                event: UIA_EVENT_ID(event),
                callback: std::sync::Arc::new(move |raw: &IUIAutomationElement| {
                    let made = arrived(raw, &ids, recorder, |sender| UiaCallback::Event {
                        sender,
                        event,
                    });
                    if let Some(made) = made {
                        sink.deliver(made);
                    }
                }),
            }
        }
        Handled::Properties { properties, .. } => Subscription::PropertyValues {
            properties: properties
                .iter()
                .map(|property| UIA_PROPERTY_ID(property.0))
                .collect(),
            callback: std::sync::Arc::new(
                move |raw: &IUIAutomationElement, property: i32, value: &VARIANT| {
                    let value = verbatim_uia::raw_variant(value);
                    let made = arrived(raw, &ids, recorder, |sender| UiaCallback::Property {
                        sender,
                        property: UiaPropertyId(property),
                        value,
                    });
                    if let Some(made) = made {
                        sink.deliver(made);
                    }
                },
            ),
        },
        Handled::Structure { .. } => Subscription::Structure {
            callback: std::sync::Arc::new(
                move |raw: &IUIAutomationElement, change: StructureChangeType| {
                    let made = arrived(raw, &ids, recorder, |sender| UiaCallback::Structure {
                        sender,
                        change: change.0,
                    });
                    if let Some(made) = made {
                        sink.deliver(made);
                    }
                },
            ),
        },
        Handled::Notification { .. } => Subscription::Notifications {
            callback: std::sync::Arc::new(
                move |raw: &IUIAutomationElement,
                      kind: NotificationKind,
                      processing: NotificationProcessing,
                      display: Option<String>,
                      activity: Option<String>| {
                    let text = |text: Option<String>| {
                        // The library reads an empty `BSTR`, a null one
                        // included, which COM reads as empty, as none: none
                        // is the empty string itself, not a miss.
                        Utf16::new(text.map_or_else(Vec::new, |text| text.encode_utf16().collect()))
                    };
                    let made = arrived(raw, &ids, recorder, |sender| UiaCallback::Notification {
                        sender,
                        kind: kind.0,
                        processing: processing.0,
                        display: text(display),
                        activity: text(activity),
                    });
                    if let Some(made) = made {
                        sink.deliver(made);
                    }
                },
            ),
        },
        Handled::ActiveTextPosition { .. } => Subscription::ActiveTextPosition {
            callback: std::sync::Arc::new(move |raw: &IUIAutomationElement, _range| {
                let made = arrived(raw, &ids, recorder, |sender| {
                    UiaCallback::ActiveTextPosition { sender }
                });
                if let Some(made) = made {
                    sink.deliver(made);
                }
            }),
        },
    }
}

/// The library's tree scope of `handled`.
const fn tree_scope(handled: &Handled) -> UiaTreeScope {
    let (Handled::Event { scope, .. }
    | Handled::Properties { scope, .. }
    | Handled::Structure { scope }
    | Handled::Notification { scope }
    | Handled::ActiveTextPosition { scope }) = handled;
    match scope {
        TreeScope::Element => TreeScope_Element,
        TreeScope::Subtree => TreeScope_Subtree,
    }
}

impl UiaEventApi for Live {
    type Group = Group;
    type Handler = ();
    type Focus = Focus;
    type Sink = UiaSink<Element>;

    fn create_event_handler_group(&mut self) -> Result<Result<Group, i32>, Infallible> {
        code(self.uia.create_event_handler_group().map(Group))
    }

    fn add_handler(
        &mut self,
        group: &Group,
        handled: &Handled,
        request: &Request,
        route: Route,
        sink: UiaSink<Element>,
    ) -> Result<Result<(), i32>, Infallible> {
        let subscription = subscription(handled, request.0.ids(), sink, self.recorder());
        code(
            group
                .0
                .add(subscription, tree_scope(handled), &request.0, logged(route)),
        )
    }

    fn add_event_handler_group(
        &mut self,
        element: &Element,
        group: &Group,
    ) -> Result<Result<(), i32>, Infallible> {
        let element = self.opened(element).element();
        code(self.uia.add_event_handler_group(element, &group.0))
    }

    fn remove_event_handler_group(
        &mut self,
        element: &Element,
        group: &Group,
    ) -> Result<Result<(), i32>, Infallible> {
        let element = self.opened(element).element();
        code(self.uia.remove_event_handler_group(element, &group.0))
    }

    fn add_focus_handler(
        &mut self,
        request: &Request,
        sink: UiaSink<Element>,
    ) -> Result<Result<Focus, i32>, Infallible> {
        let ids: std::sync::Arc<[i32]> = request.0.ids().into();
        let recorder = self.recorder();
        let callback = std::sync::Arc::new(move |raw: &IUIAutomationElement| {
            #[cfg(test)]
            crate::reader::shell::contained::focus::came();
            let made = arrived(raw, &ids, recorder, |sender| UiaCallback::Focus { sender });
            if let Some(made) = made {
                sink.deliver(made);
            }
        });
        let added = self
            .uia
            .add_focus_handler(&request.0, callback, logged(Route::Desktop));
        #[cfg(test)]
        if let Ok(focus) = &added {
            crate::reader::shell::contained::focus::focus_own_window(&self.uia, &request.0, focus);
        }
        code(added.map(Focus))
    }

    fn remove_focus_handler(&mut self, focus: &Focus) -> Result<Result<(), i32>, Infallible> {
        code(self.uia.remove_focus_handler(&focus.0))
    }
}
