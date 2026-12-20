//! Turkish-aware normalization, FTS query building, chunking and snippets.
//! Mirrors the original Python implementation exactly so existing indexes stay valid.

use unicode_normalization::{UnicodeNormalization, char::canonical_combining_class};

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Lowercase using Turkish rules (I→ı, İ→i).
pub fn tr_lower(text: &str) -> String {
    let mapped: String = text
        .chars()
        .map(|c| match c {
            'I' => 'ı',
            'İ' => 'i',
            _ => c,
        })
        .collect();
    mapped.to_lowercase().replace("i\u{307}", "i")
}

/// Fold for searching: lowercase and map Turkish/accented letters to ASCII.
pub fn fold(text: &str) -> String {
    let lowered: String = tr_lower(text)
        .chars()
        .map(|c| match c {
            'ı' => 'i',
            'ç' => 'c',
            'ğ' => 'g',
            'ö' => 'o',
            'ş' => 's',
            'ü' => 'u',
            _ => c,
        })
        .collect();
    if lowered.is_ascii() {
        return lowered;
    }
    lowered.nfkd().filter(|c| canonical_combining_class(*c) == 0).collect()
}

/// Byte ranges of `\w+` runs.
pub fn word_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if is_word_char(c) {
            start.get_or_insert(i);
        } else if let Some(s) = start.take() {
            spans.push((s, i));
        }
    }
    if let Some(s) = start {
        spans.push((s, text.len()));
    }
    spans
}

fn find_words(text: &str) -> Vec<String> {
    word_spans(text).into_iter().map(|(s, e)| text[s..e].to_string()).collect()
}

pub fn tokens(text: &str) -> Vec<String> {
    find_words(&fold(text))
}

/// Turn a user query into a safe FTS5 MATCH expression (quoted words, prefix on the last).
pub fn fts_query(query: &str) -> String {
    let toks = tokens(query);
    let Some(last) = toks.last() else {
        return String::new();
    };
    let mut parts: Vec<String> = toks.iter().map(|t| format!("\"{t}\"")).collect();
    if last.chars().count() >= 2 {
        let n = parts.len();
        parts[n - 1] = format!("\"{last}\"*");
    }
    parts.join(" ")
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chunk {
    pub text: String,
    pub location: String,
}

/// Split text into chunks of ~`size` words with `overlap` words of overlap.
pub fn chunk_text(text: &str, location: &str, size: usize, overlap: usize) -> Vec<Chunk> {
    assert!(size > overlap, "size must be greater than overlap");
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out = Vec::new();
    let step = size - overlap;
    let mut i = 0;
    while i < words.len() {
        let end = (i + size).min(words.len());
        out.push(Chunk { text: words[i..end].join(" "), location: location.to_string() });
        if i + size >= words.len() {
            break;
        }
        i += step;
    }
    out
}

pub const CHUNK_WORDS: usize = 180;
pub const CHUNK_OVERLAP: usize = 30;

/// Whitespace-split `text`; each word's folded tokens are computed by folding the text once.
pub fn words_with_tokens(text: &str) -> (Vec<&str>, Vec<Vec<String>>) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let folded = fold(text);
    let fwords: Vec<&str> = folded.split_whitespace().collect();
    if fwords.len() == words.len() {
        let toks = fwords.iter().map(|w| find_words(w)).collect();
        (words, toks)
    } else {
        let toks = words.iter().map(|w| tokens(w)).collect();
        (words, toks)
    }
}

/// A short excerpt (≤ `width` chars) around the first query-word match (exact or prefix, like highlight/FTS).
pub fn snippet(text: &str, query: &str, width: usize) -> String {
    let qt = tokens(query);
    let (words, wt) = words_with_tokens(text);
    let matches_token = |t: &String| qt.iter().any(|q| (q.chars().count() >= 2 && t.starts_with(q.as_str())) || t == q);
    let pos = wt.iter().position(|ts| ts.iter().any(matches_token)).unwrap_or(0);
    let start = pos.saturating_sub(12);
    let end = (start + 40).min(words.len());
    let out = words[start..end].join(" ");
    if out.chars().count() > width {
        let cut: String = out.chars().take(width).collect();
        format!("{cut}…")
    } else {
        out
    }
}

/// Byte ranges in the original text matching the query words (prefix match, like the search).
pub fn highlight_spans(text: &str, query: &str) -> Vec<(usize, usize)> {
    let qt = tokens(query);
    let mut spans = Vec::new();
    for (s, e) in word_spans(text) {
        let f = fold(&text[s..e]);
        if qt.iter().any(|q| q.chars().count() >= 2 && f.starts_with(q.as_str())) || qt.contains(&f) {
            spans.push((s, e));
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folding_matches_python() {
        assert_eq!(fold("ÇALIŞMA"), "calisma");
        assert_eq!(fold("çalışma"), "calisma");
        assert_eq!(fold("calisma"), "calisma");
        assert_eq!(fold("İstanbul"), fold("istanbul"));
        assert_eq!(fold("ISTANBUL"), "istanbul");
        assert_eq!(fold("Şükrü Öğüt"), "sukru ogut");
        assert_eq!(fold("café Ünite"), "cafe unite");
        assert_eq!(tr_lower("IİıiĞ"), "ıiıiğ");
    }

    #[test]
    fn fts_query_quotes_and_prefix() {
        assert_eq!(fts_query("bütçe \"rapor"), "\"butce\" \"rapor\"*");
        assert_eq!(fts_query("   "), "");
        assert_eq!(fts_query("AND OR NOT"), "\"and\" \"or\" \"not\"*");
        assert_eq!(fts_query("a"), "\"a\"");
    }

    #[test]
    fn chunking_overlaps() {
        let text = (0..400).map(|i| format!("w{i}")).collect::<Vec<_>>().join(" ");
        let ch = chunk_text(&text, "", 180, 30);
        assert_eq!(ch.len(), 3);
        assert!(ch[1].text.starts_with("w150 "));
        assert!(ch[2].text.ends_with("w399"));
        assert!(chunk_text("", "", 180, 30).is_empty());
    }

    #[test]
    fn snippet_and_highlight() {
        let t = "Proje bütçe raporunu güncelleyin. Toplantı notlarında Python vurgulayın.";
        assert!(snippet(t, "butce raporu", 220).contains("bütçe"));
        let spans = highlight_spans(t, "butce raporu");
        let marked: Vec<&str> = spans.iter().map(|&(s, e)| &t[s..e]).collect();
        assert_eq!(marked, vec!["bütçe", "raporunu"]);
    }

    #[test]
    fn snippet_centers_on_prefix_match() {
        let lead = (0..60).map(|i| format!("kelime{i}")).collect::<Vec<_>>().join(" ");
        let t = format!("{lead} bütçe raporlarımızı onayladık devamı burada");
        let s = snippet(&t, "rapor", 160);
        assert!(s.contains("raporlarımızı"), "expected prefix match in snippet: {s}");
    }

    #[test]
    fn words_with_tokens_matches_per_word() {
        let text = "ÇALIŞMA İstanbul'da  kitaplarımız\u{a0}café Ünite";
        let (words, wt) = words_with_tokens(text);
        assert_eq!(words, text.split_whitespace().collect::<Vec<_>>());
        for (w, t) in words.iter().zip(wt) {
            assert_eq!(t, tokens(w));
        }
    }
}
