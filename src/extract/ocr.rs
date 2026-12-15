//! OCR through the Windows built-in engine (no model files to ship; reads Turkish letters well).

use crate::embed::BoxError;

#[cfg(windows)]
mod imp {
    use super::BoxError;
    use std::sync::OnceLock;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
    };
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::core::Interface;

    thread_local! {
        static COM_READY: () = unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); };
    }

    pub fn available() -> bool {
        static OK: OnceLock<bool> = OnceLock::new();
        *OK.get_or_init(|| {
            COM_READY.with(|_| {});
            OcrEngine::TryCreateFromUserProfileLanguages().is_ok()
        })
    }

    pub fn ocr_image_bytes(data: &[u8]) -> Result<String, BoxError> {
        COM_READY.with(|_| {});
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream.cast::<windows::Storage::Streams::IOutputStream>()?)?;
        writer.WriteBytes(data)?;
        writer.StoreAsync()?.join()?;
        writer.FlushAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let rs: IRandomAccessStream = stream.cast()?;
        let decoder = BitmapDecoder::CreateAsync(&rs)?.join()?;
        let (w, h) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
        let max = OcrEngine::MaxImageDimension()?;
        let bitmap = if w > max || h > max {
            let scale = max as f64 / w.max(h) as f64;
            let tf = BitmapTransform::new()?;
            tf.SetScaledWidth((w as f64 * scale) as u32)?;
            tf.SetScaledHeight((h as f64 * scale) as u32)?;
            decoder
                .GetSoftwareBitmapTransformedAsync(
                    BitmapPixelFormat::Bgra8,
                    BitmapAlphaMode::Premultiplied,
                    &tf,
                    ExifOrientationMode::IgnoreExifOrientation,
                    ColorManagementMode::DoNotColorManage,
                )?
                .join()?
        } else {
            decoder.GetSoftwareBitmapAsync()?.join()?
        };
        Ok(engine.RecognizeAsync(&bitmap)?.join()?.Text()?.to_string_lossy())
    }
}

#[cfg(not(windows))]
mod imp {
    use super::BoxError;
    pub fn available() -> bool {
        false
    }
    pub fn ocr_image_bytes(_: &[u8]) -> Result<String, BoxError> {
        Err("no OCR engine available on this platform".into())
    }
}

pub use imp::{available, ocr_image_bytes};
