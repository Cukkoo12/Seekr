use super::ocr;
use crate::embed::BoxError;
use std::path::Path;
use std::sync::Arc;

const MIN_LETTERS: usize = 25;

/// True when a page's text layer is empty or debris (custom-encoded fonts often extract as
/// a few stray symbols): such pages are rendered and read with OCR instead.
fn unreadable(text: &str) -> bool {
    let t = text.trim();
    let letters = t.chars().filter(|c| c.is_alphanumeric()).count();
    let visible = t.chars().filter(|c| !c.is_whitespace()).count();
    letters < MIN_LETTERS || (letters as f32) / (visible as f32) < 0.5
}

/// Text layer per page; pages without usable text are rendered by Windows and read with OCR.
pub fn read(path: &Path) -> Result<Vec<(String, String)>, BoxError> {
    let bytes: Arc<[u8]> = std::fs::read(path)?.into();
    let extracted = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem_by_pages(&bytes));
    let text_failed = !matches!(extracted, Ok(Ok(_)));
    let text_pages: Vec<String> = extracted.ok().and_then(|r| r.ok()).unwrap_or_default();
    let ocr_ok = ocr::available();
    let total = if text_pages.is_empty() && ocr_ok { winpdf::page_count(&bytes) } else { text_pages.len() };
    if text_failed && total == 0 {
        return Err("could not read this PDF (damaged, encrypted or unsupported)".into());
    }
    let mut texts: Vec<String> = (0..total).map(|i| text_pages.get(i).map(|t| t.trim().to_string()).unwrap_or_default()).collect();
    let mut ocr_pages = vec![false; total];
    if ocr_ok {
        let need: Vec<usize> = (0..total).filter(|&i| unreadable(&texts[i])).collect();
        if !need.is_empty() {
            let mut rendered = winpdf::ocr_pages(&bytes, &need);
            let mut doc: Option<lopdf::Document> = None;
            for i in need {
                let mut t = rendered.remove(&i).unwrap_or_default();
                if t.trim().is_empty() {
                    // fall back to the images embedded in the page
                    if doc.is_none() {
                        doc = lopdf::Document::load_mem(&bytes).ok();
                    }
                    t = doc.as_ref().map(|d| ocr_page(d, (i + 1) as u32)).unwrap_or_default();
                }
                if !t.trim().is_empty() {
                    texts[i] = t.trim().to_string();
                    ocr_pages[i] = true;
                }
            }
        }
    }
    Ok(texts
        .into_iter()
        .enumerate()
        .filter(|(_, t)| !t.is_empty())
        .map(|(i, t)| (if ocr_pages[i] { format!("p. {} (OCR)", i + 1) } else { format!("p. {}", i + 1) }, t))
        .collect())
}

/// Windows' built-in PDF renderer: draws pages to images that the OCR engine can read.
#[cfg(windows)]
mod winpdf {
    use super::ocr;
    use std::collections::HashMap;
    use std::sync::Arc;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Storage::Streams::{DataReader, DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::core::Interface;

    const RENDER_WIDTH: f32 = 1800.0; // ~200 dpi on an A4 page
    const MAX_RENDER_HEIGHT: f32 = 9000.0;

    fn open(bytes: &[u8]) -> windows::core::Result<PdfDocument> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream.cast::<windows::Storage::Streams::IOutputStream>()?)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.join()?;
        writer.FlushAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let rs: IRandomAccessStream = stream.cast()?;
        PdfDocument::LoadFromStreamAsync(&rs)?.join() // fails for encrypted files
    }

    fn render_png(doc: &PdfDocument, index: u32) -> windows::core::Result<Vec<u8>> {
        let page = doc.GetPage(index)?;
        let size = page.Size()?;
        let (pw, ph) = (size.Width.max(1.0), size.Height.max(1.0));
        // Preserve aspect ratio even for very tall/narrow pages.
        let scale = (RENDER_WIDTH / pw).min(MAX_RENDER_HEIGHT / ph);
        let opts = PdfPageRenderOptions::new()?;
        opts.SetDestinationWidth(((pw * scale).round() as u32).max(1))?;
        opts.SetDestinationHeight(((ph * scale).round() as u32).max(1))?;
        let out = InMemoryRandomAccessStream::new()?;
        let out_rs: IRandomAccessStream = out.cast()?;
        page.RenderWithOptionsToStreamAsync(&out_rs, &opts)?.join()?;
        let len = out.Size()? as u32;
        let reader = DataReader::CreateDataReader(&out.GetInputStreamAt(0)?)?;
        reader.LoadAsync(len)?.join()?;
        let mut png = vec![0u8; len as usize];
        reader.ReadBytes(&mut png)?;
        Ok(png)
    }

    pub fn page_count(bytes: &Arc<[u8]>) -> usize {
        let bytes = Arc::clone(bytes);
        ocr::on_worker(move || open(&bytes).and_then(|d| d.PageCount()).unwrap_or(0) as usize).unwrap_or(0)
    }

    /// OCR text of the given 0-based pages (pages that fail are simply missing from the result).
    pub fn ocr_pages(bytes: &Arc<[u8]>, pages: &[usize]) -> HashMap<usize, String> {
        let (bytes, pages) = (Arc::clone(bytes), pages.to_vec());
        ocr::on_worker(move || {
            let mut out = HashMap::new();
            let Ok(doc) = open(&bytes) else { return out };
            for i in pages {
                if let Ok(png) = render_png(&doc, i as u32) {
                    if let Ok(text) = ocr::ocr_blocking(&png) {
                        out.insert(i, text);
                    }
                }
            }
            out
        })
        .unwrap_or_default()
    }
}

#[cfg(not(windows))]
mod winpdf {
    use std::collections::HashMap;
    use std::sync::Arc;
    pub fn page_count(_: &Arc<[u8]>) -> usize {
        0
    }
    pub fn ocr_pages(_: &Arc<[u8]>, _: &[usize]) -> HashMap<usize, String> {
        HashMap::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{raw_to_bmp, unreadable};

    #[test]
    fn debris_pages_are_detected() {
        assert!(unreadable("› ü"));
        assert!(unreadable("Å"));
        assert!(unreadable(""));
        assert!(unreadable("\u{1}\u{2}\u{3} ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~ ####"));
        assert!(!unreadable("Birinci sayfa: merhaba dunya, bu satir yeterince uzun bir metindir."));
    }

    #[test]
    fn raw_to_bmp_rejects_overflow_and_invalid_dims() {
        assert!(raw_to_bmp(&[0; 16], 0, 1, 3).is_none());
        assert!(raw_to_bmp(&[0; 16], usize::MAX, 2, 3).is_none());
        assert!(raw_to_bmp(&[1, 2, 3], 1, 1, 3).is_some());
    }
}

fn ocr_page(doc: &lopdf::Document, page: u32) -> String {
    let Some(&page_id) = doc.get_pages().get(&page) else { return String::new() };
    let Ok(images) = doc.get_page_images(page_id) else { return String::new() };
    let mut parts = Vec::new();
    for img in images {
        if let Some(encoded) = encode_image(doc, &img) {
            if let Ok(t) = ocr::ocr_image_bytes(&encoded) {
                if !t.trim().is_empty() {
                    parts.push(t);
                }
            }
        }
    }
    parts.join("\n")
}

/// JPEG streams are decoded down to the JPEG bytes (A85/Flate wrappers removed);
/// raw 8-bit Gray/RGB pixels become a BMP. CCITT/JBIG2/JPX images are not supported yet.
fn encode_image(doc: &lopdf::Document, img: &lopdf::xobject::PdfImage) -> Option<Vec<u8>> {
    const LIMIT: usize = 256 * 1024 * 1024;
    let filters: Vec<String> = img.filters.clone().unwrap_or_default();
    let mut stream = doc.get_object(img.id).ok()?.as_stream().ok()?.clone();
    match filters.last().map(String::as_str) {
        Some("DCTDecode") => {
            let before: Vec<lopdf::Object> =
                filters[..filters.len() - 1].iter().map(|f| lopdf::Object::Name(f.as_bytes().to_vec())).collect();
            if before.is_empty() {
                stream.dict.remove(b"Filter");
            } else {
                stream.dict.set("Filter", lopdf::Object::Array(before));
            }
            return stream.decompressed_content_with_limit(LIMIT).ok();
        }
        _ if filters.iter().any(|f| matches!(f.as_str(), "JPXDecode" | "CCITTFaxDecode" | "JBIG2Decode")) => return None,
        _ => {}
    }
    if img.bits_per_component != Some(8) {
        return None;
    }
    let channels = match img.color_space.as_deref() {
        Some("DeviceRGB") => 3,
        Some("DeviceGray") => 1,
        _ => return None,
    };
    let raw = stream.decompressed_content_with_limit(LIMIT).ok()?;
    let (Ok(w), Ok(h)) = (usize::try_from(img.width), usize::try_from(img.height)) else {
        return None;
    };
    raw_to_bmp(&raw, w, h, channels)
}

fn raw_to_bmp(raw: &[u8], w: usize, h: usize, channels: usize) -> Option<Vec<u8>> {
    const LIMIT: usize = 256 * 1024 * 1024;
    if w == 0 || h == 0 || !matches!(channels, 1 | 3) {
        return None;
    }
    let expected = w.checked_mul(h)?.checked_mul(channels)?;
    if raw.len() < expected {
        return None;
    }
    let row_len = w.checked_mul(3)?.checked_add(3)? & !3;
    let size = 54usize.checked_add(row_len.checked_mul(h)?)?;
    if size > LIMIT || w > i32::MAX as usize || h > i32::MAX as usize || size > u32::MAX as usize {
        return None;
    }
    let mut bmp = Vec::with_capacity(size);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(size as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&54u32.to_le_bytes());
    bmp.extend_from_slice(&40u32.to_le_bytes());
    bmp.extend_from_slice(&(w as i32).to_le_bytes());
    bmp.extend_from_slice(&(h as i32).to_le_bytes());
    bmp.extend_from_slice(&1u16.to_le_bytes());
    bmp.extend_from_slice(&24u16.to_le_bytes());
    bmp.extend_from_slice(&[0; 24]);
    for y in (0..h).rev() {
        let start = bmp.len();
        for x in 0..w {
            let p = (y * w + x) * channels;
            if channels == 3 {
                bmp.extend_from_slice(&[raw[p + 2], raw[p + 1], raw[p]]);
            } else {
                bmp.extend_from_slice(&[raw[p]; 3]);
            }
        }
        bmp.resize(start + row_len, 0);
    }
    Some(bmp)
}
