use super::ocr;
use crate::embed::BoxError;
use std::path::Path;

const MIN_CHARS: usize = 25;

/// Text layer per page; pages without text are OCR'd from the images they contain.
pub fn read(path: &Path) -> Result<Vec<(String, String)>, BoxError> {
    let bytes = std::fs::read(path)?;
    let pages = pdf_extract::extract_text_from_mem_by_pages(&bytes).map_err(|e| e.to_string())?;
    let mut doc: Option<lopdf::Document> = None;
    let mut out = Vec::new();
    for (i, page_text) in pages.iter().enumerate() {
        let n = (i + 1) as u32;
        let mut text = page_text.trim().to_string();
        let mut loc = format!("p. {n}");
        if text.chars().count() < MIN_CHARS && ocr::available() {
            if doc.is_none() {
                doc = lopdf::Document::load_mem(&bytes).ok();
            }
            let ocr_text = doc.as_ref().map(|d| ocr_page(d, n)).unwrap_or_default();
            if !ocr_text.is_empty() {
                text = format!("{text}\n{ocr_text}").trim().to_string();
                loc = format!("p. {n} (OCR)");
            }
        }
        if !text.is_empty() {
            out.push((loc, text));
        }
    }
    Ok(out)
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
    raw_to_bmp(&raw, img.width as usize, img.height as usize, channels)
}

fn raw_to_bmp(raw: &[u8], w: usize, h: usize, channels: usize) -> Option<Vec<u8>> {
    if raw.len() < w * h * channels || w == 0 || h == 0 {
        return None;
    }
    let row_len = (w * 3).div_ceil(4) * 4;
    let size = 54 + row_len * h;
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
