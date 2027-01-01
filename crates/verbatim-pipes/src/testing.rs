//! What this crate's unit tests share: a frame of plain bytes.

use crate::transport::put_frame;

/// The frame of `body`.
pub(crate) fn framed(body: &[u8]) -> Vec<u8> {
    let mut frame = Vec::new();
    put_frame(&mut frame, |buffer| {
        buffer.extend_from_slice(body);
        Ok(())
    })
    .expect("framed");
    frame
}
