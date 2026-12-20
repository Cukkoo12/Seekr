//! Text extraction by file type. Each reader returns (location, text) pairs.

mod docx;
mod markup;
pub mod ocr;
mod pdf;

use crate::embed::BoxError;
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Html,
    Rtf,
    Docx,
    Pdf,
    Image,
}

fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    Some(match ext.as_str() {
        "txt" | "md" | "csv" | "log" | "json" => Kind::Text,
        "html" | "htm" => Kind::Html,
        "rtf" => Kind::Rtf,
        "docx" => Kind::Docx,
        "pdf" => Kind::Pdf,
        "png" | "jpg" | "jpeg" | "bmp" | "tif" | "tiff" | "webp" => Kind::Image,
        _ => return None,
    })
}

pub fn supported(path: &Path) -> bool {
    kind_of(path).is_some()
}

pub fn is_image(path: &Path) -> bool {
    kind_of(path) == Some(Kind::Image)
}

pub fn read_text(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let enc = if bytes[0] == 0xFF { encoding_rs::UTF_16LE } else { encoding_rs::UTF_16BE };
        return enc.decode_with_bom_removal(bytes).0.into_owned();
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    match std::str::from_utf8(body) {
        Ok(s) => s.to_string(),
        // cp1254 (Turkish) is common on Windows
        Err(_) => encoding_rs::WINDOWS_1254.decode_without_bom_handling(body).0.into_owned(),
    }
}

/// Read a file's text. Third-party parsers may panic on malformed files: that becomes an error
/// for this file instead of crashing the whole app.
pub fn extract(path: &Path) -> Result<Vec<(String, String)>, BoxError> {
    std::panic::catch_unwind(|| extract_inner(path))
        .unwrap_or_else(|_| Err(format!("could not read {}: the file is damaged or unsupported", path.display()).into()))
}

fn extract_inner(path: &Path) -> Result<Vec<(String, String)>, BoxError> {
    match kind_of(path) {
        Some(Kind::Text) => Ok(vec![(String::new(), read_text(&std::fs::read(path)?))]),
        Some(Kind::Html) => Ok(vec![(String::new(), markup::html_to_text(&read_text(&std::fs::read(path)?)))]),
        Some(Kind::Rtf) => Ok(vec![(String::new(), markup::rtf_to_text(&read_text(&std::fs::read(path)?)))]),
        Some(Kind::Docx) => docx::read(path),
        Some(Kind::Pdf) => pdf::read(path),
        Some(Kind::Image) => {
            if !ocr::available() {
                return Ok(vec![]); // no OCR engine: images simply contribute no text
            }
            Ok(vec![("OCR".to_string(), ocr::ocr_image_bytes(&std::fs::read(path)?)?)])
        }
        None => Ok(vec![]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_turkish_encodings() {
        assert_eq!(read_text("çalışma".as_bytes()), "çalışma");
        assert_eq!(read_text(b"\xEF\xBB\xBFmerhaba"), "merhaba");
        assert_eq!(read_text(b"\xE7al\xFD\xFEma"), "çalışma"); // windows-1254
        let utf16: Vec<u8> = [0xFFu8, 0xFE].into_iter().chain("öğrenci".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(read_text(&utf16), "öğrenci");
    }

    #[test]
    fn supported_extensions() {
        assert!(supported(Path::new("x.PDF")) && supported(Path::new("a.docx")) && !supported(Path::new("x.exe")));
    }
}
