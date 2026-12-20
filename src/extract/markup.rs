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

const INLINE_TAGS: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "cite", "code", "del", "em", "font", "i", "ins", "kbd", "mark", "q", "s", "samp",
    "small", "span", "strong", "sub", "sup", "time", "u", "var",
];

fn tag_name(raw: &str) -> &str {
    let s = raw.strip_prefix('/').unwrap_or(raw);
    let end = s.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(s.len());
    &s[..end]
}

/// Visible text of an HTML document: tags, comments, `<script>`, `<style>` and `<noscript>` are dropped.
/// Inline tags do not split surrounding words (e.g. `<b>rapor</b>umuz` stays `raporumuz`).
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
        let block = ["script", "style", "noscript"].into_iter().find(|t| {
            lower[i + 1..].starts_with(t) && !lower[i + 1 + t.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
        });
        if let Some(tag) = block {
            let close = format!("</{tag}");
            let after = lower[i..].find(&close).map(|p| i + p).unwrap_or(bytes.len());
            i = lower[after..].find('>').map(|p| after + p + 1).unwrap_or(bytes.len());
            continue;
        }
        let gt = html[i..].find('>').map(|p| i + p).unwrap_or(bytes.len());
        let name = tag_name(&lower[i + 1..gt]);
        if !INLINE_TAGS.contains(&name) {
            text.push(' ');
        }
        i = (gt + 1).min(bytes.len());
    }
    decode_entities(&text).split_whitespace().collect::<Vec<_>>().join(" ")
}

fn codepage_encoding(cpg: u32) -> &'static encoding_rs::Encoding {
    match cpg {
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        1252 => encoding_rs::WINDOWS_1252,
        1253 => encoding_rs::WINDOWS_1253,
        1254 => encoding_rs::WINDOWS_1254,
        1255 => encoding_rs::WINDOWS_1255,
        1256 => encoding_rs::WINDOWS_1256,
        1257 => encoding_rs::WINDOWS_1257,
        1258 => encoding_rs::WINDOWS_1258,
        28599 => encoding_rs::WINDOWS_1254,
        65001 => encoding_rs::UTF_8,
        _ => encoding_rs::WINDOWS_1254,
    }
}

fn starts_with_dest(slice: &[char], dest: &str) -> bool {
    let dc: Vec<char> = dest.chars().collect();
    if slice.len() < dc.len() || !slice[..dc.len()].iter().eq(dc.iter()) {
        return false;
    }
    if dest == "\\*" {
        return true;
    }
    // require a word boundary so e.g. "\inform" does not match "\info"
    slice.get(dc.len()).is_none_or(|c| !c.is_ascii_alphabetic())
}

/// Skip one RTF fallback unit after `\uN` (either a `\'xx` escape or a single character).
fn skip_rtf_fallback(b: &[char], mut i: usize, count: usize) -> usize {
    for _ in 0..count {
        if i >= b.len() {
            break;
        }
        if b[i] == '\\' && b.get(i + 1) == Some(&'\'') {
            i = (i + 4).min(b.len());
        } else {
            i += 1;
        }
    }
    i
}

/// Visible text of an RTF document (control words, fonts/colour tables and metadata are dropped).
pub fn rtf_to_text(rtf: &str) -> String {
    let b: Vec<char> = rtf.chars().collect();
    let mut out = String::new();
    let mut depth = 0usize;
    let mut skip_from: Option<usize> = None; // depth at which an ignorable destination started
    let mut uc_stack: Vec<usize> = vec![1]; // default RTF \uc value is 1
    let mut encoding = encoding_rs::WINDOWS_1254;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            '{' => {
                depth += 1;
                let cur_uc = *uc_stack.last().unwrap_or(&1);
                uc_stack.push(cur_uc);
                // destinations that carry no visible text
                let rest = &b[i + 1..(i + 16).min(b.len())];
                if skip_from.is_none()
                    && ["\\*", "\\fonttbl", "\\colortbl", "\\stylesheet", "\\info", "\\pict", "\\header", "\\footer"]
                        .iter()
                        .any(|d| starts_with_dest(rest, d))
                {
                    skip_from = Some(depth);
                }
                i += 1;
            }
            '}' => {
                if skip_from == Some(depth) {
                    skip_from = None;
                }
                if uc_stack.len() > 1 {
                    uc_stack.pop();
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
                        out.push_str(&encoding.decode_without_bom_handling(&[v]).0);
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
                    match word.as_str() {
                        "uc" => {
                            if let Ok(v) = param.parse::<usize>() {
                                if let Some(top) = uc_stack.last_mut() {
                                    *top = v.min(16);
                                }
                            }
                        }
                        "ansicpg" => {
                            if let Ok(cpg) = param.parse::<u32>() {
                                encoding = codepage_encoding(cpg);
                            }
                        }
                        "par" | "line" | "row" if skip_from.is_none() => out.push('\n'),
                        "tab" | "cell" if skip_from.is_none() => out.push(' '),
                        "u" => {
                            if skip_from.is_none() {
                                if let Some(ch) = param.parse::<i32>().ok().and_then(|v| char::from_u32(v.rem_euclid(65536) as u32)) {
                                    out.push(ch);
                                }
                            }
                            let skip = *uc_stack.last().unwrap_or(&1);
                            i = skip_rtf_fallback(&b, i, skip);
                        }
                        _ => {}
                    }
                } else {
                    if skip_from.is_none() {
                        match n {
                            '\\' | '{' | '}' => out.push(n),
                            '~' => out.push(' '),
                            '_' => out.push('-'),
                            _ => {} // \- optional hyphen, etc.
                        }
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
            <style>.a{color:red}</style><script>var x = "<b>no</b>";</script><noscript>hidden</noscript></head>
            <body><!-- hidden --><h1>Dans&nbsp;Eden</h1><p class="x">B&#252;t&#xE7;e <b>rapor</b>umuz</p></body></html>"#;
        assert_eq!(html_to_text(html), "Flamingo & Neon Dans Eden Bütçe raporumuz");
    }

    #[test]
    fn rtf_text_and_turkish_escapes() {
        let rtf = r"{\rtf1\ansi\deff0{\fonttbl{\f0 Arial;}}{\*\generator Word;}\pard B\'fct\'e7e raporu\par Yeni sat\'fdr \u351?imdi\par}";
        assert_eq!(rtf_to_text(rtf), "Bütçe raporu Yeni satır şimdi");
    }

    #[test]
    fn rtf_handles_uc0_escaped_fallback_codepage_and_dest_boundaries() {
        let uc0 = r"{\rtf1\ansi\uc0 \u351imdi \uc1\u351\'feimdi}";
        assert_eq!(rtf_to_text(uc0), "şimdi şimdi");
        let cp1252 = r"{\rtf1\ansi\ansicpg1252 caf\'e9}";
        assert_eq!(rtf_to_text(cp1252), "café");
        let boundary = r"{\rtf1\ansi{\inform ok}{\info secret}}";
        assert_eq!(rtf_to_text(boundary), "ok");
    }
}
