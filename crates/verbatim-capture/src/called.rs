//! A COM call's failure, parsed once into the cases the recorder acts on.

/// Why a COM call gave no object.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoObject {
    /// It succeeded and gave no object: there is none.
    Absent,
    /// It failed.
    Failed,
}

/// `read`, its failure parsed into [`NoObject`].
pub(crate) fn object<T>(read: windows::core::Result<T>) -> Result<T, NoObject> {
    read.map_err(|error| {
        if error.code().is_ok() {
            NoObject::Absent
        } else {
            NoObject::Failed
        }
    })
}
