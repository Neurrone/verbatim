//! The texts of a control that a rule can name, each one row.

use verbatim_model::property::{BesideIdentity, props};

use crate::known::{MsaaKnown, Says, UiaGives, UiaKnown};

/// Makes [`Text`], and [`SpokenText`] and [`EarlyText`] of its first two groups.
/// A text stands in the group of who has it. One of both interfaces that is not
/// spoken, or of MSAA alone, has none yet: it needs a new group.
macro_rules! texts {
    (
        Spoken { $($spoken:ident = $spoken_name:literal:
            $spoken_property:ident, $spoken_known:ident, $spoken_given:ident, $spoken_says:ident;)+ }
        Listener { $($early:ident = $early_name:literal:
            $early_property:ident, $early_says:ident;)+ }
        Uia { $($uia:ident = $uia_name:literal:
            $uia_property:ident, $uia_known:ident, $uia_says:ident;)+ }
    ) => {
        crate::names! {
            /// A text of a control.
            #[derive(serde::Serialize, serde::Deserialize)]
            Text {
                $($spoken = $spoken_name,)+
                $($early = $early_name,)+
                $($uia = $uia_name,)+
            }

            /// A text that is spoken: the ones a rule can change, and the ones that
            /// can be missing.
            #[derive(serde::Serialize, serde::Deserialize)]
            SpokenText { $($spoken = $spoken_name,)+ }

            /// A text of a UI Automation element that the listener has with each event.
            #[derive(serde::Serialize, serde::Deserialize)]
            EarlyText { $($early = $early_name,)+ }
        }

        impl Text {
            /// The property that holds it.
            #[must_use]
            pub const fn property(self) -> BesideIdentity {
                match self {
                    $(Self::$spoken => BesideIdentity::of::<props::$spoken_property>(),)+
                    $(Self::$early => BesideIdentity::of::<props::$early_property>(),)+
                    $(Self::$uia => BesideIdentity::of::<props::$uia_property>(),)+
                }
            }

            /// The earliest that UI Automation has it.
            #[must_use]
            pub const fn uia_known(self) -> UiaKnown {
                match self {
                    $(Self::$spoken => UiaKnown::$spoken_known,)+
                    $(Self::$early)|+ => UiaKnown::Event,
                    $(Self::$uia => UiaKnown::$uia_known,)+
                }
            }

            /// The earliest that MSAA has it, or `None` for one of UI Automation
            /// alone. No text is read before a focus is accepted.
            #[must_use]
            pub const fn msaa_known(self) -> Option<MsaaKnown> {
                match self {
                    $(Self::$spoken)|+ => Some(MsaaKnown::Turn),
                    $(Self::$early)|+ | $(Self::$uia)|+ => None,
                }
            }

            /// Whether UI Automation always gives it. Only a spoken text can be
            /// tested for being missing, so the others count as always given.
            #[must_use]
            pub const fn uia_gives(self) -> UiaGives {
                match self {
                    $(Self::$spoken => UiaGives::$spoken_given,)+
                    $(Self::$early)|+ | $(Self::$uia)|+ => UiaGives::Always,
                }
            }

            /// What a test of it says of the control.
            #[must_use]
            pub const fn says(self) -> Says {
                match self {
                    $(Self::$spoken => Says::$spoken_says,)+
                    $(Self::$early => Says::$early_says,)+
                    $(Self::$uia => Says::$uia_says,)+
                }
            }

            /// The same among those that the listener has, if it is one.
            #[must_use]
            pub const fn early(self) -> Option<EarlyText> {
                match self {
                    $(Self::$early => Some(EarlyText::$early),)+
                    $(Self::$spoken)|+ | $(Self::$uia)|+ => None,
                }
            }
        }

        impl From<SpokenText> for Text {
            fn from(text: SpokenText) -> Self {
                match text {
                    $(SpokenText::$spoken => Self::$spoken,)+
                }
            }
        }

        impl From<EarlyText> for Text {
            fn from(text: EarlyText) -> Self {
                match text {
                    $(EarlyText::$early => Self::$early,)+
                }
            }
        }
    };
}

// A row: the text's name in a rule file; the property that holds it; when UI
// Automation has it; whether it always gives it, for a spoken one; and what a test
// of it says of the control.
texts! {
    // Of a control in both interfaces, and spoken.
    Spoken {
        Name = "name": Name, Event, Always, Which;
        Value = "value": Value, Turn, Sometimes, Which;
        Description = "description": Description, Turn, Always, Nothing;
    }
    // Of a UI Automation element alone, and brought by every event the listener
    // hears, so that a refusal of Verbatim's own that names it is judged there.
    Listener {
        AutomationId = "automation-id": AutomationId, WhichAndWhere;
        UiaClassName = "uia-class-name": ClassName, WhichAndWhere;
    }
    // Any other of a UI Automation element alone.
    Uia {
        Framework = "framework": FrameworkId, Event, Where;
        ProviderDescription = "provider-description": ProviderDescription, Event, Nothing;
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::property::PROPERTIES;

    use super::Text;

    /// A text named as a property is held by that one. The others have a name of
    /// their own in rule files.
    #[test]
    fn a_text_with_a_propertys_name_is_held_by_it() {
        for text in Text::ALL {
            let name = text.name().replace('-', " ");
            if let Some(named) = PROPERTIES.iter().find(|each| each.name == name) {
                assert_eq!(text.property().id(), named.id, "{name}");
            }
        }
    }
}
