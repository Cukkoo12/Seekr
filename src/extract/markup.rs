//! Plain text from HTML and RTF, so markup never ends up in the search index or the snippets.

fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find(';').filter(|&e| e <= 10);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            let ch = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                _ => name.strip_prefix('#').and_then(|n| {
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok(),
                        None => n.parse::<u32>().ok(),
                    };
                    code.and_then(char::from_u32)
                }),
            };
            ch.map(|c| (c, e))
        });
        match decoded {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Visible text of an HTML document: tags, comments, `<script>` and `<style>` are dropped.
pub fn html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase(); // same byte offsets as `html`
    let bytes = html.as_bytes();
    let mut text = String::with_capacity(html.len() / 2);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            let end = html[i..].find('<').map(|p| i + p).unwrap_or(bytes.len());
            text.push_str(&html[i..end]);
            i = end;
            continue;
        }
        if lower[i..].starts_with("<!--") {
            i = lower[i + 4..].find("-->").map(|p| i + 4 + p + 3).unwrap_or(bytes.len());
            continue;
        }
        let block = ["script", "style"].into_iter().find(|t| {
            lower[i + 1..].starts_with(t) && !lower[i + 1 + t.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
        });
        if let Some(tag) = block {
            let close = format!("</{tag}");
            let after = lower[i..].find(&close).map(|p| i + p).unwrap_or(bytes.len());
            i = lower[after..].find('>').map(|p| after + p + 1).unwrap_or(bytes.len());
            continue;
        }
        i = html[i..].find('>').map(|p| i + p + 1).unwrap_or(bytes.len());
        text.push(' ');
    }
    decode_entities(&text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Visible text of an RTF document (control words, fonts/colour tables and metadata are dropped).
pub fn rtf_to_text(rtf: &str) -> String {
    let b: Vec<char> = rtf.chars().collect();
    let mut out = String::new();
    let mut depth = 0usize;
    let mut skip_from: Option<usize> = None; // depth at which an ignorable destination started
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            '{' => {
                depth += 1;
                // destinations that carry no visible text
                let rest: String = b[i + 1..(i + 14).min(b.len())].iter().collect();
                if skip_from.is_none()
                    && ["\\*", "\\fonttbl", "\\colortbl", "\\stylesheet", "\\info", "\\pict", "\\header", "\\footer"]
                        .iter()
                        .any(|d| rest.starts_with(d))
                {
                    skip_from = Some(depth);
                }
                i += 1;
            }
            '}' => {
                if skip_from == Some(depth) {
                    skip_from = None;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            '\\' => {
                i += 1;
                let Some(&n) = b.get(i) else { break };
                if n == '\'' {
                    let hex: String = b[i + 1..(i + 3).min(b.len())].iter().collect();
                    if let (Ok(v), None) = (u8::from_str_radix(&hex, 16), skip_from) {
                        out.push_str(&encoding_rs::WINDOWS_1254.decode_without_bom_handling(&[v]).0);
                    }
                    i += 3;
                } else if n.is_ascii_alphabetic() {
                    let start = i;
                    while i < b.len() && b[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word: String = b[start..i].iter().collect();
                    let num_start = i;
                    if i < b.len() && (b[i] == '-' || b[i].is_ascii_digit()) {
                        i += 1;
                        while i < b.len() && b[i].is_ascii_digit() {
                            i += 1;
                        }
                    }
                    let param: String = b[num_start..i].iter().collect();
                    if i < b.len() && b[i] == ' ' {
                        i += 1; // the delimiter space belongs to the control word
                    }
                    if skip_from.is_none() {
                        match word.as_str() {
                            "par" | "line" | "row" => out.push('\n'),
                            "tab" | "cell" => out.push(' '),
                            "u" => {
                                if let Some(ch) = param.parse::<i32>().ok().and_then(|v| char::from_u32(v.rem_euclid(65536) as u32)) {
                                    out.push(ch);
                                }
                                i += 1; // the ANSI fallback character
                            }
                            _ => {}
                        }
                    }
                } else {
                    if skip_from.is_none() && matches!(n, '\\' | '{' | '}') {
                        out.push(n);
                    }
                    i += 1;
                }
            }
            '\r' | '\n' => i += 1,
            _ => {
                if skip_from.is_none() {
                    out.push(c);
                }
                i += 1;
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_markup_is_dropped() {
        let html = r#"<!DOCTYPE html><html lang="tr"><head><meta charset="UTF-8"><title>Flamingo &amp; Neon</title>
            <style>.a{color:red}</style><script>var x = "<b>no</b>";</script></head>
            <body><!-- hidden --><h1>Dans&nbsp;Eden</h1><p class="x">B&#252;t&#xE7;e <b>raporu</b></p></body></html>"#;
        assert_eq!(html_to_text(html), "Flamingo & Neon Dans Eden Bütçe raporu");
    }

    #[test]
    fn rtf_text_and_turkish_escapes() {
        let rtf = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}{\*\generator Word;}\pard B\'fct\'e7e raporu\par Yeni sat\'fdr \u351?imdi\par}";
        assert_eq!(rtf_to_text(rtf), "Bütçe raporu Yeni satır şimdi");
    }
}
