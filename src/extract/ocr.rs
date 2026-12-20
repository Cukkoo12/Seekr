//! OCR through the Windows built-in engine (no model files to ship; reads Turkish letters well).

use crate::embed::BoxError;

#[cfg(windows)]
mod imp {
    use super::BoxError;
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Mutex, OnceLock};
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
    };
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
    use windows::core::Interface;

    type Task = Box<dyn FnOnce() + Send>;

    /// All Windows Runtime work runs on one dedicated multithreaded-apartment thread. Calling
    /// the blocking `join()` from a thread whose COM apartment is something else (for example
    /// after ONNX Runtime initialised it) can spin forever.
    fn worker() -> &'static Mutex<Sender<Task>> {
        static TX: OnceLock<Mutex<Sender<Task>>> = OnceLock::new();
        TX.get_or_init(|| {
            let (tx, rx) = channel::<Task>();
            std::thread::Builder::new()
                .name("seekr-winrt".into())
                .spawn(move || {
                    unsafe {
                        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    }
                    for task in rx {
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
                    }
                })
                .expect("could not start the Windows Runtime worker");
            Mutex::new(tx)
        })
    }

    /// Run `f` on the Windows Runtime worker thread and wait for its result.
    pub fn on_worker<R: Send + 'static>(f: impl FnOnce() -> R + Send + 'static) -> Option<R> {
        let (rtx, rrx) = channel();
        let task: Task = Box::new(move || {
            let _ = rtx.send(f());
        });
        worker().lock().ok()?.send(task).ok()?;
        rrx.recv().ok()
    }

    pub fn available() -> bool {
        use std::time::{Duration, Instant};
        static STATE: OnceLock<Mutex<Option<(bool, Instant)>>> = OnceLock::new();
        let m = STATE.get_or_init(|| Mutex::new(None));
        if let Ok(g) = m.lock() {
            if let Some((ok, checked_at)) = *g {
                // Keep `true` permanently; re-check `false` occasionally so a newly installed
                // OCR language pack works without restarting Seekr.
                if ok || checked_at.elapsed() < Duration::from_secs(30) {
                    return ok;
                }
            }
        }
        let ok = on_worker(|| OcrEngine::TryCreateFromUserProfileLanguages().is_ok()).unwrap_or(false);
        if let Ok(mut g) = m.lock() {
            *g = Some((ok, Instant::now()));
        }
        ok
    }

    pub fn ocr_image_bytes(data: &[u8]) -> Result<String, BoxError> {
        let data = data.to_vec();
        on_worker(move || ocr_blocking(&data).map_err(|e| e.to_string()))
            .ok_or_else(|| BoxError::from("the OCR worker is not running"))?
            .map_err(BoxError::from)
    }

    /// Must run on the worker thread.
    pub fn ocr_blocking(data: &[u8]) -> Result<String, BoxError> {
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

#[cfg(windows)]
pub(crate) use imp::{on_worker, ocr_blocking};
pub use imp::{available, ocr_image_bytes};
