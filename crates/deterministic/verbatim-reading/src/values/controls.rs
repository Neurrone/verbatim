//! The properties of a text's controls: one set read of each, a window's own
//! facts once for all the controls in it, and for all the nodes a walk reads.

use verbatim_model::WindowHandle;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::UiaProperty;
use verbatim_protocol::peer::batch::ReadSet;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use super::uia_values::{Told, Uia};
use super::{alone, answers, cache_for};
use crate::facts::header_text::Headers;
use crate::platform::{Apis, Call, CallError, Platform};
use verbatim_protocol::peer::PropertyReads;
use verbatim_windows_calls::property_rows::rows;

/// What is read of each control of a text.
#[derive(Debug)]
pub(crate) struct ControlReads<E> {
    properties: Vec<UiaProperty>,
    /// What each control's element holds in its cache: what `properties` are
    /// read from.
    pub(crate) cache: Vec<UiaPropertyId>,
    /// The headers of the cells among them that programs read.
    headers: Headers<E>,
    windows: WindowsMet,
}

/// The facts of the windows a step's nodes are in, each read once for all the
/// nodes of one window. A read that failed is not kept.
#[derive(Debug, Default)]
pub(crate) struct WindowsMet(Vec<((WindowHandle, PropertyId), Option<PropertyValue>)>);

impl WindowsMet {
    /// `property` of a node in `window`, by `read` unless it is a fact of the
    /// window that has been read.
    pub(super) fn once(
        &mut self,
        window: WindowHandle,
        property: PropertyId,
        read: impl FnOnce() -> Call<Option<PropertyValue>>,
    ) -> Call<Option<PropertyValue>> {
        if !of_window(property) {
            return read();
        }
        let key = (window, property);
        if let Some((_, fact)) = self.0.iter().find(|(met, _)| *met == key) {
            return Ok(fact.clone());
        }
        let fact = read()?;
        self.0.push((key, fact.clone()));
        Ok(fact)
    }
}

/// Whether `property` is a fact of a node's nearest window, which each
/// node in the window shares, as UI Automation's row for it says. MSAA answers
/// each of those of the window too, which [`rows`] is held to; one that MSAA alone
/// answers is read of each object.
const fn of_window(property: PropertyId) -> bool {
    match rows(property).uia {
        Some(row) => row.conversion.is_of_the_window(),
        None => false,
    }
}

impl<E> ControlReads<E> {
    pub(crate) fn new<R>(set: &ReadSet<R>) -> Self {
        let properties = set.of_uia();
        Self {
            cache: cache_for(&properties),
            headers: Headers::none(),
            properties,
            windows: WindowsMet::default(),
        }
    }

    /// Reads the headers of those of `cells` that are cells, in `window`, by
    /// programs, for [`Self::read`].
    ///
    /// # Errors
    ///
    /// A refusal, or a replay's miss.
    pub(crate) fn read_headers<'c, P: Apis<Element = E>>(
        &mut self,
        platform: &mut Platform<P>,
        window: WindowHandle,
        cells: impl Iterator<Item = &'c E>,
    ) -> Call<()>
    where
        E: 'c,
    {
        let asked = &self.properties;
        self.headers.read(platform, window, cells, asked)
    }

    /// The properties of `element`, a control in `window` with
    /// [`Self::cache`] cached, and what a program told of it.
    ///
    /// # Errors
    ///
    /// None that the application or the window makes: a property that failed,
    /// or whose object has gone, carries its failure.
    pub(crate) fn read<P: Apis<Element = E>>(
        &mut self,
        platform: &mut Platform<P>,
        element: &P::Element,
        window: WindowHandle,
        told: Told,
    ) -> Call<PropertyReads> {
        let mut uia = Uia {
            platform,
            element,
            window,
            told,
            headers: &self.headers,
            selectable: None,
        };
        let windows = &mut self.windows;
        let properties = self.properties.iter().map(|asked| (asked.id(), *asked));
        let read = answers(properties, |asked| {
            windows.once(window, asked.id(), || alone(uia.read(asked)))
        });
        read.map_err(CallError::from)
    }
}
