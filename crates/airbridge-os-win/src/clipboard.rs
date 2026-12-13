//! Windows Clipboard adapter implementing [`ClipboardPort`] with `arboard`,
//! `image`, and Windows Imaging Component (WIC) in-RAM HEIC decoding.

use std::borrow::Cow;
use std::path::Path;

use async_trait::async_trait;

use airbridge_core::domain::error::{CoreError, CoreResult};
use airbridge_core::ports::ClipboardPort;

/// Windows implementation of [`ClipboardPort`].
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsClipboard;

impl WindowsClipboard {
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[async_trait]
impl ClipboardPort for WindowsClipboard {
    async fn copy_text(&self, text: &str) -> CoreResult<()> {
        let owned = text.to_string();
        tokio::task::spawn_blocking(move || {
            let mut clipboard = arboard::Clipboard::new()
                .map_err(|e| CoreError::OsIntegration(format!("clipboard init failed: {e}")))?;
            clipboard
                .set_text(owned)
                .map_err(|e| CoreError::OsIntegration(format!("clipboard set_text failed: {e}")))
        })
        .await
        .map_err(|e| CoreError::OsIntegration(format!("clipboard task failed: {e}")))?
    }

    async fn copy_image_from_path(&self, path: &Path) -> CoreResult<bool> {
        let path_buf = path.to_path_buf();
        tokio::task::spawn_blocking(move || copy_image_sync(&path_buf))
            .await
            .map_err(|e| CoreError::OsIntegration(format!("clipboard image task failed: {e}")))?
    }
}

fn copy_image_sync(path: &Path) -> CoreResult<bool> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();

    let (width, height, rgba_bytes) = match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" => {
            let img = image::open(path).map_err(|e| {
                CoreError::OsIntegration(format!("failed to decode standard image: {e}"))
            })?;
            let rgba = img.to_rgba8();
            let (w, h) = rgba.dimensions();
            (w as usize, h as usize, rgba.into_raw())
        }
        "heic" | "heif" => match decode_heic_with_wic(path) {
            Ok(Some(decoded)) => decoded,
            Ok(None) => return Ok(false),
            Err(err) => {
                tracing::warn!(error = %err, "WIC HEIC decode unavailable; skipping auto-clipboard");
                return Ok(false);
            }
        },
        _ => return Ok(false),
    };

    let mut clipboard = arboard::Clipboard::new()
        .map_err(|e| CoreError::OsIntegration(format!("clipboard init failed: {e}")))?;
    let image_data = arboard::ImageData {
        width,
        height,
        bytes: Cow::Owned(rgba_bytes),
    };
    clipboard
        .set_image(image_data)
        .map_err(|e| CoreError::OsIntegration(format!("clipboard set_image failed: {e}")))?;

    Ok(true)
}

#[cfg(windows)]
fn decode_heic_with_wic(path: &Path) -> CoreResult<Option<(usize, usize, Vec<u8>)>> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GENERIC_READ, RPC_E_CHANGED_MODE};
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
        WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };

    struct ComGuard {
        should_uninit: bool,
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                // SAFETY: Paired with a successful CoInitializeEx on the same thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    // SAFETY: Standard COM initialization on a blocking worker thread.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _com_guard = if hr.is_ok() {
        ComGuard {
            should_uninit: true,
        }
    } else if hr == RPC_E_CHANGED_MODE {
        ComGuard {
            should_uninit: false,
        }
    } else {
        return Err(CoreError::OsIntegration(format!(
            "CoInitializeEx failed: {hr:?}"
        )));
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: WIC COM calls with valid pointers and initialized COM apartment.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(
                |e| CoreError::OsIntegration(format!("CoCreateInstance(WIC) failed: {e}")),
            )?;

        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| {
                CoreError::OsIntegration(format!(
                    "WIC CreateDecoderFromFilename failed (HEIF codec may be missing): {e}"
                ))
            })?;

        let frame = decoder
            .GetFrame(0)
            .map_err(|e| CoreError::OsIntegration(format!("WIC GetFrame(0) failed: {e}")))?;

        let mut width = 0_u32;
        let mut height = 0_u32;
        frame
            .GetSize(&mut width, &mut height)
            .map_err(|e| CoreError::OsIntegration(format!("WIC GetSize failed: {e}")))?;

        let converter = factory
            .CreateFormatConverter()
            .map_err(|e| CoreError::OsIntegration(format!("WIC CreateFormatConverter: {e}")))?;

        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppRGBA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| {
                CoreError::OsIntegration(format!("WIC FormatConverter::Initialize failed: {e}"))
            })?;

        let stride = width
            .checked_mul(4)
            .ok_or_else(|| CoreError::OsIntegration("image stride overflow".into()))?;
        let total_bytes = (stride as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| CoreError::OsIntegration("image buffer size overflow".into()))?;
        let mut rgba = vec![0_u8; total_bytes];

        converter
            .CopyPixels(std::ptr::null(), stride, &mut rgba)
            .map_err(|e| CoreError::OsIntegration(format!("WIC CopyPixels failed: {e}")))?;

        Ok(Some((width as usize, height as usize, rgba)))
    }
}

#[cfg(not(windows))]
fn decode_heic_with_wic(_path: &Path) -> CoreResult<Option<(usize, usize, Vec<u8>)>> {
    Ok(None)
}
