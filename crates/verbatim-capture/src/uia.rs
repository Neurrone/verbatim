//! UI Automation itself: the client, its elements as one call reads them,
//! and every event of every application. It makes raw calls of its own,
//! never through `verbatim-uia`, so that a misreading there is found at
//! replay rather than recorded.

use std::collections::BTreeMap;

use verbatim_world::format::{Hwnd, Property, Value, WorldTime};
use windows::UI::UIAutomation::Core::CoreAutomationRegistrar;
use windows::Win32::Foundation::{
    CO_E_OBJNOTCONNECTED, RPC_E_DISCONNECTED, RPC_E_SERVER_DIED, RPC_E_SERVER_DIED_DNE,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, CUIAutomationRegistrar, IUIAutomation6, IUIAutomationCacheRequest,
    IUIAutomationElement, IUIAutomationRegistrar, IUIAutomationTreeWalker, TreeScope,
    TreeScope_Children, TreeScope_Element, UIA_E_ELEMENTNOTAVAILABLE, UIA_PROPERTY_ID,
    UIAutomationPropertyInfo, UIAutomationType_Int, UIAutomationType_String,
};
use windows::core::{Error, GUID, Result, w};

use crate::capture::Arrival;
use crate::clock::Clock;
use crate::desktop::handle;
use crate::elements::{Failure, Found, Tree};
use crate::names;
use crate::variant::{named, runtime_id, value};

mod events;
mod text;

pub use events::{Raised, Sink, asked, listen};
pub use text::UiaText;

/// The process's timeouts in milliseconds, Verbatim's own
/// (`books/dev/src/reference/crates/verbatim-uia.md`).
const CONNECTION_TIMEOUT: u32 = 2_000;
const TRANSACTION_TIMEOUT: u32 = 10_000;

/// UI Automation, on a thread in the multithreaded apartment.
pub struct Uia {
    client: IUIAutomation6,
    walker: IUIAutomationTreeWalker,
    /// Asks for an element with every property.
    one: IUIAutomationCacheRequest,
    /// Asks for its children too, in the raw view.
    children: IUIAutomationCacheRequest,
    /// Every property's id and name.
    properties: Vec<(UIA_PROPERTY_ID, String)>,
    clock: Clock,
    /// [`verbatim_world::format::Header::custom_properties`].
    pub custom_properties: BTreeMap<String, i32>,
    /// [`verbatim_world::format::Header::custom_annotations`].
    pub custom_annotations: BTreeMap<String, i32>,
}

impl Uia {
    /// Joins this thread to the multithreaded apartment and creates the
    /// client. Nothing else in the process may use UI Automation until it
    /// returns.
    ///
    /// # Errors
    ///
    /// When UI Automation refuses.
    pub fn new(clock: Clock) -> Result<Self> {
        // SAFETY: joins this thread to the apartment; no pointer is passed.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        // SAFETY: creates a system class in this process.
        let client: IUIAutomation6 =
            unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }?;
        // SAFETY: a local call on the live client.
        unsafe { client.SetConnectionTimeout(CONNECTION_TIMEOUT) }?;
        // SAFETY: as above.
        unsafe { client.SetTransactionTimeout(TRANSACTION_TIMEOUT) }?;
        // SAFETY: as above.
        let walker = unsafe { client.RawViewWalker() }?;
        // SAFETY: as above.
        let one = unsafe { client.CreateCacheRequest() }?;
        let custom_properties = register()?;
        let listed = names::PROPERTIES.iter().zip(names::FIRST_PROPERTY..);
        let listed = listed.map(|(name, id)| (UIA_PROPERTY_ID(id), (*name).to_owned()));
        let own = custom_properties.iter();
        let own = own.map(|(name, id)| (UIA_PROPERTY_ID(*id), name.clone()));
        let properties: Vec<_> = listed.chain(own).collect();
        for (property, _) in &properties {
            // SAFETY: a local call on the live request.
            unsafe { one.AddProperty(*property) }?;
        }
        // SAFETY: as above.
        let children = unsafe { one.Clone() }?;
        // SAFETY: as above.
        let raw = unsafe { client.RawViewCondition() }?;
        // SAFETY: as above, with a live condition.
        unsafe { children.SetTreeFilter(&raw) }?;
        let both = TreeScope(TreeScope_Element.0 | TreeScope_Children.0);
        // SAFETY: as above.
        unsafe { children.SetTreeScope(both) }?;
        let annotations = ANNOTATIONS.iter().map(|guid| {
            let registered = CoreAutomationRegistrar::RegisterAnnotationType(*guid)?;
            Ok((name(guid), registered.LocalId))
        });
        Ok(Self {
            client,
            walker,
            one,
            children,
            properties,
            clock,
            custom_properties,
            custom_annotations: annotations.collect::<Result<_>>()?,
        })
    }

    /// Takes back every event asked for.
    ///
    /// # Errors
    ///
    /// When UI Automation refuses.
    pub fn stop(&self) -> Result<()> {
        // SAFETY: a call on the live client.
        unsafe { self.client.RemoveAllEventHandlers() }
    }

    /// The desktop's element, which is served in this process.
    ///
    /// # Errors
    ///
    /// When there is no answer.
    pub fn root(&self) -> std::result::Result<Found<IUIAutomationElement>, Failure> {
        let began = self.clock.now();
        // SAFETY: a call on the live client with a live request.
        let root = unsafe { self.client.GetRootElementBuildCache(&self.one) };
        self.found(began, root, false)
    }

    /// An event, with its sender as it arrived.
    ///
    /// # Errors
    ///
    /// When the sender cannot be had on this thread.
    pub fn arrived(
        &self,
        raised: Raised,
    ) -> std::result::Result<Arrival<IUIAutomationElement>, String> {
        let sender = raised.sender.resolve();
        let sender = sender.map_err(|error| format!("an event's sender was lost: {error}"))?;
        let found = self.found(raised.t, Ok(sender), false);
        Ok(Arrival::Uia {
            t: raised.t,
            signal: raised.signal,
            sender: found.map_err(|_| "an event's sender has no cache".to_owned())?,
        })
    }

    fn found(
        &self,
        began: WorldTime,
        read: Result<IUIAutomationElement>,
        children: bool,
    ) -> std::result::Result<Found<IUIAutomationElement>, Failure> {
        let ended = self.clock.now();
        let element = read.map_err(|error| {
            if error.code().is_ok() {
                Failure::None
            } else if is_gone(&error) {
                Failure::Gone(ended)
            } else {
                Failure::Failed
            }
        })?;
        // Some senders of File Explorer's events have none.
        let runtime_id = runtime_id(&element).unwrap_or_default();
        let mut names = Vec::new();
        let mut cached = |property: UIA_PROPERTY_ID, ignore_default| {
            // SAFETY: a local read of a live element's cache.
            let read = unsafe { element.GetCachedPropertyValueEx(property, ignore_default) };
            match read {
                Ok(read) => value(&read, &mut names),
                Err(error) => Value::Failed(error.code().0),
            }
        };
        let props = self.properties.iter().map(|(id, name)| {
            let property = Property {
                plain: cached(*id, false),
                ex: cached(*id, true),
                remote: None,
            };
            (name.clone(), property)
        });
        Ok(Found {
            id: named(&runtime_id),
            runtime_id,
            props: props.collect(),
            named: names,
            children: if children {
                self.cached_children(began, &element)
            } else {
                None
            },
            node: element,
            began,
            ended,
        })
    }

    /// The children read with an element, none when they cannot be had.
    fn cached_children(
        &self,
        began: WorldTime,
        element: &IUIAutomationElement,
    ) -> Option<Vec<Found<IUIAutomationElement>>> {
        // SAFETY: a local read of a live element's cache.
        let array = match unsafe { element.GetCachedChildren() } {
            Ok(array) => array,
            // No error and no array: it has none.
            Err(none) if none.code().is_ok() => return Some(Vec::new()),
            Err(_) => return None,
        };
        // SAFETY: a local read of a live array.
        let length = unsafe { array.Length() }.ok()?;
        let children = (0..length).map(|index| {
            // SAFETY: as above, with an index inside it.
            let child = unsafe { array.GetElement(index) };
            self.found(began, child, false).ok()
        });
        children.collect()
    }
}

impl Tree for Uia {
    type Node = IUIAutomationElement;
    type Text = UiaText;

    fn read(
        &mut self,
        node: &IUIAutomationElement,
        children: bool,
    ) -> std::result::Result<Found<IUIAutomationElement>, Failure> {
        let request = if children { &self.children } else { &self.one };
        let began = self.clock.now();
        // SAFETY: a call on a live element with a live request.
        let read = unsafe { node.BuildUpdatedCache(request) };
        self.found(began, read, children)
    }

    fn parent(
        &mut self,
        node: &IUIAutomationElement,
    ) -> std::result::Result<Found<IUIAutomationElement>, Failure> {
        let began = self.clock.now();
        // SAFETY: as above.
        let parent = unsafe { self.walker.GetParentElementBuildCache(node, &self.one) };
        self.found(began, parent, false)
    }

    fn focused(&mut self) -> std::result::Result<Found<IUIAutomationElement>, Failure> {
        let began = self.clock.now();
        // SAFETY: a call on the live client with a live request.
        let focused = unsafe { self.client.GetFocusedElementBuildCache(&self.children) };
        self.found(began, focused, true)
    }

    fn of_window(
        &mut self,
        hwnd: Hwnd,
    ) -> std::result::Result<Found<IUIAutomationElement>, Failure> {
        let hwnd = handle(hwnd);
        let began = self.clock.now();
        // SAFETY: as above; any handle is tolerated, failing.
        let element = unsafe {
            self.client
                .ElementFromHandleBuildCache(hwnd, &self.children)
        };
        self.found(began, element, true)
    }

    fn text(&mut self, node: &IUIAutomationElement) -> Option<UiaText> {
        UiaText::of(node, self.clock)
    }
}

/// The custom properties NVDA reads, registered as it registers them
/// (`source/UIAHandler/customProps.py`), so that their ids are known here.
fn register() -> Result<BTreeMap<String, i32>> {
    // SAFETY: creates a system class in this process.
    let registrar: IUIAutomationRegistrar =
        unsafe { CoCreateInstance(&CUIAutomationRegistrar, None, CLSCTX_INPROC_SERVER) }?;
    let number = UIAutomationType_Int;
    let properties = [
        (
            GUID::from_u128(0x92a0_53da_2969_4021_bf27_514c_fc2e_4a69),
            w!("ItemIndex"),
            number,
        ),
        (
            GUID::from_u128(0xabbf_5c45_5ccc_47b7_bb4e_87cb_87bb_d162),
            w!("ItemCount"),
            number,
        ),
        (
            GUID::from_u128(0xfa17_0ab3_3229_4e7c_827f_dd05_ee04_81d9),
            w!("Word.MathML"),
            UIAutomationType_String,
        ),
    ];
    let ids = properties.map(|(guid, programmatic, kind)| {
        let info = UIAutomationPropertyInfo {
            guid,
            pProgrammaticName: programmatic,
            r#type: kind,
        };
        // SAFETY: `info` and its name outlive the call.
        let id = unsafe { registrar.RegisterProperty(&raw const info) }?;
        Ok((name(&guid), id))
    });
    ids.into_iter().collect()
}

/// The custom annotation types NVDA registers
/// (`source/UIAHandler/customAnnotations.py`): a resolved and a draft
/// comment, and a bookmark.
const ANNOTATIONS: [GUID; 3] = [
    GUID::from_u128(0xa015_030c_5b44_4eac_b0cc_21ba_35de_6d07),
    GUID::from_u128(0x26ba_ebc6_591e_4116_bbcf_e9a7_996c_d169),
    GUID::from_u128(0x2533_0951_a372_4db9_a88a_8513_7ad0_08d2),
];

/// A GUID as the header writes it.
fn name(guid: &GUID) -> String {
    format!("{{{guid:?}}}")
}

/// Whether a failed call says that the element or its application went.
fn is_gone(error: &Error) -> bool {
    /// The application's process ended before the call, and during it.
    const ENDED: [u32; 3] = [0x8007_06BA, 0x8007_06BE, 0x8007_06BF];
    error.code().0.cast_unsigned() == UIA_E_ELEMENTNOTAVAILABLE
        || ENDED.contains(&error.code().0.cast_unsigned())
        || [
            RPC_E_DISCONNECTED,
            CO_E_OBJNOTCONNECTED,
            RPC_E_SERVER_DIED,
            RPC_E_SERVER_DIED_DNE,
        ]
        .contains(&error.code())
}
