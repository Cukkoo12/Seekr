use crate::embed::BoxError;
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use std::io::Read;
use std::path::Path;

pub fn read(path: &Path) -> Result<Vec<(String, String)>, BoxError> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path)?)?;
    let mut xml = Vec::new();
    zip.by_name("word/document.xml")?.read_to_end(&mut xml)?;
    Ok(vec![(String::new(), parse(&xml)?)])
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
}
