//! The check of a setting's value against what its synthesizer takes.

use crate::driver::SynthError;
use verbatim_model::synth::{SettingDescriptor, SettingId, SettingValue};

/// Validates a value against the descriptor with the given id, returning the
/// descriptor-appropriate [`SynthError::Setting`] when it does not fit.
pub(crate) fn validate<'a>(
    descriptors: impl IntoIterator<Item = &'a SettingDescriptor>,
    id: &SettingId,
    value: &SettingValue,
) -> Result<(), SynthError> {
    let descriptor = descriptors
        .into_iter()
        .find(|descriptor| descriptor.id() == id)
        .ok_or_else(|| SynthError::Setting(format!("unknown setting {id}")))?;
    match (descriptor, value) {
        (SettingDescriptor::Numeric { min, max, .. }, SettingValue::Number(number)) => {
            if (*min..=*max).contains(number) {
                Ok(())
            } else {
                Err(SynthError::Setting(format!(
                    "setting {id} value {number} outside {min}..={max}"
                )))
            }
        }
        (SettingDescriptor::Choice { options, .. }, SettingValue::Choice(choice)) => {
            if options.iter().any(|(option_id, _)| option_id == choice) {
                Ok(())
            } else {
                Err(SynthError::Setting(format!(
                    "setting {id} has no option {choice}"
                )))
            }
        }
        (SettingDescriptor::Toggle { .. }, SettingValue::Toggle(_)) => Ok(()),
        _ => Err(SynthError::Setting(format!(
            "setting {id} value has the wrong type"
        ))),
    }
}
