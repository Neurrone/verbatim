//! DXGI Desktop Duplication of the first output, read into a buffer of
//! raw BGRA frames: the screen copy the recording process's video and the
//! agent's `capture-desktop` take. Duplication takes the frames the compositor presents and never
//! waits on a GDI copy, which on a machine whose compositor renders in
//! software held a GDI blit for seconds through a console flood; ffmpeg's
//! own duplication sources need a device with video support, which the
//! Microsoft Basic Render Driver does not offer, so the output is
//! duplicated here on a plain device. The pointer is not drawn.

use std::io;

use windows::Win32::Foundation::{E_ACCESSDENIED, HMODULE};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_FLAG, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, IDXGIDevice,
    IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

/// The first output's duplication, with a texture its frames are copied
/// into for reading.
pub struct Duplication {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutputDuplication,
    staging: ID3D11Texture2D,
    /// Its width and height, in pixels.
    pub size: (usize, usize),
}

impl Duplication {
    /// Duplicates the first output of the default adapter.
    ///
    /// # Errors
    ///
    /// No device, or the output cannot be duplicated.
    pub fn new() -> io::Result<Self> {
        let mut device = None;
        let mut context = None;
        // SAFETY: the out pointers point at locals that outlive the call;
        // no adapter, software module or feature levels are passed.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_FLAG(0),
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
        }
        .map_err(|error| io::Error::other(format!("no Direct3D 11 device: {error}")))?;
        let device: ID3D11Device = device.ok_or_else(|| io::Error::other("no device"))?;
        let context = context.ok_or_else(|| io::Error::other("no device context"))?;
        let duplication = duplicate(&device)?;
        // SAFETY: the duplication is a live interface.
        let desc = unsafe { duplication.GetDesc() };
        let (width, height) = (desc.ModeDesc.Width, desc.ModeDesc.Height);
        let texture = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0.cast_unsigned(),
            ..D3D11_TEXTURE2D_DESC::default()
        };
        let mut staging = None;
        // SAFETY: the description is complete and the out pointer points at
        // a local; no initial data is given.
        unsafe { device.CreateTexture2D(&raw const texture, None, Some(&raw mut staging)) }
            .map_err(io::Error::other)?;
        let staging = staging.ok_or_else(|| io::Error::other("no staging texture"))?;
        let size = (
            usize::try_from(width).map_err(io::Error::other)?,
            usize::try_from(height).map_err(io::Error::other)?,
        );
        Ok(Self {
            device,
            context,
            output: duplication,
            staging,
            size,
        })
    }

    /// Copies into `frame` the newest frame the compositor presented since
    /// the last call, without waiting, leaving it as it was when none was.
    /// A duplication lost, as on a mode change, is made again at once; it
    /// fails if that cannot be done, a frame cannot be copied, or either is
    /// another size ([`same_size`]). Gives the newest present time copied,
    /// on the performance counter, or `None` when no new frame was.
    ///
    /// # Errors
    ///
    /// The duplication was lost and could not be made again, or a frame
    /// could not be copied or is another size.
    pub fn take_newest(&mut self, frame: &mut [u8]) -> io::Result<Option<i64>> {
        let mut newest = None;
        loop {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            // SAFETY: the out pointers point at locals that outlive the call.
            let acquired = unsafe {
                self.output
                    .AcquireNextFrame(0, &raw mut info, &raw mut resource)
            };
            match acquired {
                Ok(()) => {
                    let copied = match resource {
                        Some(resource) if info.LastPresentTime != 0 => {
                            newest = Some(info.LastPresentTime);
                            self.copy(&resource, frame)
                        }
                        Some(_) | None => Ok(()),
                    };
                    // SAFETY: a frame was acquired, and is released once.
                    let _ = unsafe { self.output.ReleaseFrame() };
                    copied?;
                }
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(newest),
                Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST => {
                    let duplication = duplicate(&self.device)?;
                    // SAFETY: the duplication is a live interface.
                    let mode = unsafe { duplication.GetDesc() }.ModeDesc;
                    same_size(self.size, mode.Width, mode.Height)?;
                    self.output = duplication;
                }
                Err(error) => return Err(io::Error::other(format!("no frame: {error}"))),
            }
        }
    }

    /// Copies the acquired frame `resource` into `frame`, row by row.
    fn copy(&self, resource: &IDXGIResource, frame: &mut [u8]) -> io::Result<()> {
        let texture: ID3D11Texture2D = resource.cast().map_err(io::Error::other)?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: the texture is live and the out pointer points at a local.
        unsafe { texture.GetDesc(&raw mut desc) };
        same_size(self.size, desc.Width, desc.Height)?;
        // SAFETY: both textures are live, and alike in size and format.
        unsafe { self.context.CopyResource(&self.staging, &texture) };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the staging texture is CPU-readable and the out pointer
        // points at a local.
        unsafe {
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))
        }
        .map_err(|error| io::Error::other(format!("a frame could not be read: {error}")))?;
        let (width, height) = self.size;
        let row = width.saturating_mul(4);
        let pitch = usize::try_from(mapped.RowPitch).map_err(io::Error::other)?;
        for (y, out) in frame.chunks_exact_mut(row).take(height).enumerate() {
            // SAFETY: the mapping holds `height` rows `pitch` bytes apart,
            // so row `y` starts inside it.
            let start = unsafe { mapped.pData.cast::<u8>().add(y.saturating_mul(pitch)) };
            // SAFETY: each row is at least `row` bytes long, and the mapping
            // lasts until it is unmapped below.
            let source = unsafe { std::slice::from_raw_parts(start, row) };
            out.copy_from_slice(source);
        }
        // SAFETY: the texture was mapped above.
        unsafe { self.context.Unmap(&self.staging, 0) };
        Ok(())
    }
}

/// Fails unless a frame or duplication of `width` by `height` is the
/// capture's `size`, which its staging texture and ffmpeg's input have.
///
/// # Errors
///
/// The sizes differ.
pub fn same_size(size: (usize, usize), width: u32, height: u32) -> io::Result<()> {
    if (usize::try_from(width), usize::try_from(height)) == (Ok(size.0), Ok(size.1)) {
        return Ok(());
    }
    Err(io::Error::other(format!(
        "the desktop became {width}x{height} where the capture began at {}x{}",
        size.0, size.1
    )))
}

/// Duplicates the first output of `device`'s adapter. Windows denies access
/// where this process's desktop is not the one it shows.
fn duplicate(device: &ID3D11Device) -> io::Result<IDXGIOutputDuplication> {
    let dxgi: IDXGIDevice = device.cast().map_err(io::Error::other)?;
    // SAFETY: the DXGI device is live.
    let adapter = unsafe { dxgi.GetAdapter() }.map_err(io::Error::other)?;
    // SAFETY: the adapter is live; output 0 is its first.
    let output = unsafe { adapter.EnumOutputs(0) }.map_err(io::Error::other)?;
    let output: IDXGIOutput1 = output.cast().map_err(io::Error::other)?;
    // SAFETY: the output and the device are live, and the device is on the
    // output's adapter.
    unsafe { output.DuplicateOutput(device) }.map_err(|error| {
        let why = if error.code() == E_ACCESSDENIED {
            "the screen can't be captured because Windows isn't showing this desktop: \
             the Remote Desktop window may be minimized or disconnected, or the session may be locked"
        } else {
            "the desktop cannot be duplicated"
        };
        io::Error::other(format!("{why}: {error}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame or duplication of another size than the capture began at
    /// fails it, naming both sizes.
    #[test]
    fn a_duplication_of_another_size_fails_the_capture() {
        assert!(same_size((1920, 1080), 1920, 1080).is_ok());
        let error = same_size((1920, 1080), 1280, 720).expect_err("another size");
        assert_eq!(
            error.to_string(),
            "the desktop became 1280x720 where the capture began at 1920x1080"
        );
    }
}
