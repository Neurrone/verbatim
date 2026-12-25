//! The properties of a text's controls: one set read of each, a window's own
//! facts once for all the controls in it.

use verbatim_model::WindowHandle;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::UiaProperty;
use verbatim_protocol::peer::batch::ReadSet;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use super::uia_values::Uia;
use super::{alone, answers, cache_for, uia};
use crate::platform::{Apis, Call, CallError, Platform};
use verbatim_protocol::peer::PropertyReads;

/// What is read of each control of a text.
#[derive(Debug)]
pub(crate) struct ControlReads {
    properties: Vec<UiaProperty>,
    /// What each control's element holds in its cache: what `properties` are
    /// read from, and the two the walk tells a page in a cell by.
    pub(crate) cache: Vec<UiaPropertyId>,
    /// The facts of the windows met.
    windows: Vec<((WindowHandle, PropertyId), Option<PropertyValue>)>,
}

/// Whether `property` is a fact of an element's nearest window, which each
/// control in the window shares.
const fn of_window(property: PropertyId) -> bool {
    matches!(
        property,
        PropertyId::WindowClass | PropertyId::WindowControlId | PropertyId::ParentWindowClass
    )
}

impl ControlReads {
    pub(crate) fn new<R>(set: &ReadSet<R>) -> Self {
        let properties = set.of_uia();
        let mut cache = cache_for(&properties);
        cache.extend([uia::CONTROL_TYPE, uia::AUTOMATION_ID]);
        cache.sort_unstable();
        cache.dedup();
        Self {
            properties,
            cache,
            windows: Vec::new(),
        }
    }

    /// The properties of `element`, a control in `window` with
    /// [`Self::cache`] cached.
    ///
    /// # Errors
    ///
    /// None that the application or the window makes: a property that failed,
    /// or whose object has gone, carries its failure.
    pub(crate) fn read<P: Apis>(
        &mut self,
        platform: &mut Platform<P>,
        element: &P::Element,
        window: WindowHandle,
    ) -> Call<PropertyReads> {
        let mut uia = Uia {
            platform,
            element,
            window,
        };
        let windows = &mut self.windows;
        let properties = self.properties.iter().map(|asked| (asked.id(), *asked));
        let read = answers(properties, |asked| {
            let key = (window, asked.id());
            if !of_window(asked.id()) {
                return alone(uia.read(asked));
            }
            if let Some((_, fact)) = windows.iter().find(|(read, _)| *read == key) {
                return Ok(fact.clone());
            }
            let fact = alone(uia.read(asked))?;
            windows.push((key, fact.clone()));
            Ok(fact)
        });
        read.map_err(CallError::from)
    }
}
