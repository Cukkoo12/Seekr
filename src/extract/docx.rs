use crate::embed::BoxError;
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::io::Read;
use std::path::Path;

const MAX_XML_BYTES: u64 = 64 * 1024 * 1024;
const MAX_TOTAL_XML_BYTES: u64 = 96 * 1024 * 1024;

fn read_xml_bounded<R: Read>(entry: R, limit: u64) -> Result<Vec<u8>, BoxError> {
    let mut xml = Vec::new();
    entry.take(limit + 1).read_to_end(&mut xml)?;
    if xml.len() as u64 > limit {
        return Err("DOCX XML part exceeds safe size limit".into());
    }
    Ok(xml)
}

fn is_extra_text_part(name: &str) -> bool {
    if matches!(name, "word/footnotes.xml" | "word/endnotes.xml") {
        return true;
    }
    if let Some(rest) = name.strip_prefix("word/header").or_else(|| name.strip_prefix("word/footer")) {
        return rest.strip_suffix(".xml").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    }
    false
}

pub fn read(path: &Path) -> Result<Vec<(String, String)>, BoxError> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut used = 0u64;
    let mut sections = Vec::new();
    {
        let entry = zip.by_name("word/document.xml")?;
        let xml = read_xml_bounded(entry, MAX_XML_BYTES)?;
        used += xml.len() as u64;
        let body = parse(&xml)?;
        if !body.is_empty() {
            sections.push(body);
        }
    }
    let mut extras: Vec<String> = zip
        .file_names()
        .filter_map(|r| r.ok())
        .filter(|n| is_extra_text_part(n))
        .map(|n| n.into_owned())
        .collect();
    extras.sort();
    for name in extras {
        if used >= MAX_TOTAL_XML_BYTES {
            break;
        }
        let Ok(entry) = zip.by_name(&name) else { continue };
        let limit = (MAX_TOTAL_XML_BYTES - used).min(MAX_XML_BYTES);
        if let Ok(xml) = read_xml_bounded(entry, limit) {
            used += xml.len() as u64;
            if let Ok(text) = parse(&xml) {
                if !text.is_empty() {
                    sections.push(text);
                }
            }
        }
    }
    Ok(vec![(String::new(), sections.join("\n"))])
}

/// Paragraphs in document order; table rows become "cell | cell".
pub fn parse(xml: &[u8]) -> Result<String, BoxError> {
    let mut reader = Reader::from_reader(xml);
    let mut parts: Vec<String> = Vec::new();
    let (mut para, mut in_text) = (String::new(), false);
    let mut in_cell = false;
    let (mut cell, mut row): (Vec<String>, Vec<String>) = (vec![], vec![]);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Start(e) => match e.name().as_ref() {
                "w:p" => para.clear(),
                "w:t" => in_text = true,
                "w:tc" => {
                    in_cell = true;
                    cell.clear();
                }
                "w:tr" => row.clear(),
                _ => {}
            },
            Event::Empty(e) => {
                if matches!(e.name().as_ref(), "w:tab" | "w:br") {
                    para.push(' ');
                }
            }
            Event::Text(t) if in_text => para.push_str(&t.xml10_content()),
            Event::GeneralRef(r) if in_text => {
                // entity references such as &amp; arrive as separate events
                if let Some(c) = r.resolve_char_ref()? {
                    para.push(c);
                } else {
                    match r.as_ref() {
                        "amp" => para.push('&'),
                        "lt" => para.push('<'),
                        "gt" => para.push('>'),
                        "quot" => para.push('"'),
                        "apos" => para.push('\''),
                        _ => {}
                    }
                }
            }
            Event::End(e) => match e.name().as_ref() {
                "w:t" => in_text = false,
                "w:p" => {
                    let text = para.trim().to_string();
                    if in_cell {
                        if !text.is_empty() {
                            cell.push(text);
                        }
                    } else if !text.is_empty() {
                        parts.push(text);
                    }
                    para.clear();
                }
                "w:tc" => {
                    in_cell = false;
                    if !cell.is_empty() {
                        row.push(cell.join("\n"));
                    }
                }
                "w:tr" => {
                    if !row.is_empty() {
                        parts.push(row.join(" | "));
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(parts.join("\n"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn paragraphs_and_tables() {
        let xml = r#"<w:document xmlns:w="x"><w:body>
          <w:p><w:r><w:t>B&#252;t&#231;e rapor belgesi &amp; notlar</w:t></w:r></w:p>
          <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Ad</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Şükrü</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
        </w:body></w:document>"#.as_bytes();
        let text = super::parse(xml).unwrap();
        assert_eq!(text, "Bütçe rapor belgesi & notlar\nAd | Şükrü");
    }

    #[test]
    fn xml_read_is_size_bounded() {
        let data = vec![b'a'; 1024];
        assert!(super::read_xml_bounded(&data[..], 512).is_err());
        assert_eq!(super::read_xml_bounded(&data[..], 1024).unwrap().len(), 1024);
    }

    #[test]
    fn extra_part_names_match() {
        assert!(super::is_extra_text_part("word/header1.xml"));
        assert!(super::is_extra_text_part("word/footer2.xml"));
        assert!(super::is_extra_text_part("word/footnotes.xml"));
        assert!(!super::is_extra_text_part("word/header.xml"));
        assert!(!super::is_extra_text_part("word/styles.xml"));
    }
}
