//! English / Turkish messages. Selection order: set_lang() > SEEKR_LANG > saved setting > system > English.

use std::sync::atomic::{AtomicU8, Ordering};

pub const LANGS: [(&str, &str); 2] = [("en", "English"), ("tr", "Türkçe")];
static LANG: AtomicU8 = AtomicU8::new(255); // 255 = not decided yet

fn normalize(code: &str) -> Option<u8> {
    let c = code.trim().to_lowercase().replace('_', "-");
    match c.get(..2)? {
        "en" => Some(0),
        "tr" => Some(1),
        _ => None,
    }
}

#[cfg(windows)]
fn system_language() -> Option<u8> {
    use windows::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(&mut buf) };
    if n > 0 { normalize(&String::from_utf16_lossy(&buf[..(n as usize - 1)])) } else { None }
}

#[cfg(not(windows))]
fn system_language() -> Option<u8> {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().and_then(|s| normalize(&s)))
}

pub fn detect() -> u8 {
    std::env::var("SEEKR_LANG")
        .ok()
        .and_then(|s| normalize(&s))
        .or_else(|| crate::config::load_setting("lang").and_then(|v| v.as_str().and_then(normalize)))
        .or_else(system_language)
        .unwrap_or(0)
}

pub fn lang() -> &'static str {
    let mut l = LANG.load(Ordering::Relaxed);
    if l == 255 {
        l = detect();
        LANG.store(l, Ordering::Relaxed);
    }
    LANGS[l as usize].0
}

pub fn set_lang(code: &str) {
    if let Some(l) = normalize(code) {
        LANG.store(l, Ordering::Relaxed);
    }
}

fn lookup(key: &str, tr: bool) -> Option<&'static str> {
    STRINGS.iter().find(|(k, _, _)| *k == key).map(|(_, en, trs)| if tr { *trs } else { *en })
}

/// Translate `key`, replacing `{name}` placeholders from `args`.
pub fn t(key: &str, args: &[(&str, &str)]) -> String {
    let tr = lang() == "tr";
    let mut s = lookup(key, tr).or_else(|| lookup(key, false)).unwrap_or(key).to_string();
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), value);
    }
    s
}

/// Localize stored page locations: "p. 3", "s. 3", "s. 3 (OCR)", "OCR".
pub fn format_location(loc: &str) -> String {
    if loc == "OCR" {
        return t("loc.ocr", &[]);
    }
    let rest = loc.strip_prefix("p. ").or_else(|| loc.strip_prefix("s. "));
    if let Some(rest) = rest {
        let (num, ocr) = match rest.strip_suffix(" (OCR)") {
            Some(n) => (n, true),
            None => (rest, false),
        };
        if num.chars().all(|c| c.is_ascii_digit()) && !num.is_empty() {
            let base = t("loc.page", &[("n", num)]);
            return if ocr { format!("{base} ({})", t("loc.ocr", &[])) } else { base };
        }
    }
    loc.to_string()
}

pub fn format_via(via: &str) -> String {
    via.split('+').filter(|p| !p.is_empty()).map(|p| t(&format!("via.{p}"), &[])).collect::<Vec<_>>().join(" + ")
}

/// (key, English, Turkish)
const STRINGS: &[(&str, &str, &str)] = &[
    ("cli.description", "Local hybrid search over file contents", "Yerel hibrit dosya içeriği arama"),
    ("cli.help.lang", "interface language (default: auto-detect)", "arayüz dili (varsayılan: otomatik)"),
    ("cli.help.index", "index folders/files", "klasör/dosyaları indeksle"),
    ("cli.help.search", "search", "ara"),
    ("cli.help.model", "download the semantic search model", "anlamsal arama modelini indir"),
    ("cli.help.stats", "index statistics", "indeks istatistikleri"),
    ("cli.help.limit", "maximum number of results", "en fazla sonuç sayısı"),
    ("cli.model_ready", "Model ready.", "Model hazır."),
    ("cli.no_model", "Note: no semantic model, keyword search only. Download it with `Seekr.exe model`.", "Not: anlamsal model yok, yalnızca kelime araması. `Seekr.exe model` ile indirin."),
    ("cli.index_report", "Added {added}, updated {updated}, removed {removed}, skipped {skipped}, errors {errors}", "Eklenen {added}, güncellenen {updated}, silinen {removed}, atlanan {skipped}, hata {errors}"),
    ("cli.no_results", "No results.", "Sonuç yok."),
    ("cli.stats", "Files: {files} · chunks: {chunks} · vectors: {vectors}", "Dosya: {files} · parça: {chunks} · vektör: {vectors}"),
    ("via.keyword", "keyword", "kelime"),
    ("via.semantic", "semantic", "anlam"),
    ("loc.page", "p. {n}", "s. {n}"),
    ("loc.ocr", "OCR", "OCR"),
    ("ui.placeholder", "Search inside your files… (Turkish characters optional)", "Dosyaların içinde ara… (Türkçe karakter şart değil)"),
    ("ui.add_folder", "Add folder…", "Klasör ekle…"),
    ("ui.reindex", "Re-index", "Yeniden indeksle"),
    ("ui.pick_folder", "Folder to index", "İndekslenecek klasör"),
    ("ui.language", "Language", "Dil"),
    ("ui.mode.hybrid", "keyword + semantic", "kelime + anlam"),
    ("ui.mode.keyword", "keyword only (model not downloaded)", "yalnızca kelime (model indirilmedi)"),
    ("ui.summary", "{folders} folders · {files} files · {chunks} chunks · mode: {mode}", "{folders} klasör · {files} dosya · {chunks} parça · mod: {mode}"),
    ("ui.results", "{n} results", "{n} sonuç"),
    ("ui.result_one", "1 result", "1 sonuç"),
    ("ui.download_model", "Download model", "Modeli indir"),
    ("ui.model_missing_tip", "Semantic search needs a one-time ~60 MB model download.", "Anlamsal arama için bir kereye mahsus ~60 MB model indirilmesi gerekir."),
    ("ui.model_ready", "Semantic model ready.", "Anlamsal model hazır."),
    ("ui.model_failed", "Model download failed ({err}). Keyword search still works; check your internet connection and try again.", "Model indirilemedi ({err}). Kelime araması çalışmaya devam eder; internet bağlantınızı kontrol edip tekrar deneyin."),
    ("ui.model_download", "Downloading the semantic model (~60 MB, one time only)…", "Anlamsal model indiriliyor (~60 MB, yalnızca bir kez)…"),
    ("ui.model_progress", "Downloading model: {name} {done}/{total} MB", "Model indiriliyor: {name} {done}/{total} MB"),
    ("ui.indexing", "Indexing: {name}", "İndeksleniyor: {name}"),
    ("ui.progress", "{checked} files checked · {indexed} indexed · {name}", "{checked} dosya tarandı · {indexed} indekslendi · {name}"),
    ("ui.scanning", "Scanning folders… (the first pass over many files can take a while)", "Klasörler taranıyor… (çok dosyalı klasörlerde ilk tarama uzun sürebilir)"),
    ("ui.folders", "Folders", "Klasörler"),
    ("ui.remove", "Remove", "Kaldır"),
    ("ui.close", "Close", "Kapat"),
    ("ui.empty.title", "Start by adding a folder", "Bir klasör ekleyerek başla"),
    ("ui.empty.body", "Seekr searches the text inside your files. Nothing leaves this computer.", "Seekr dosyalarının içindeki yazıyı arar. Hiçbir şey bu bilgisayardan çıkmaz."),
    ("ui.idle.hint", "Type a word or a sentence.", "Bir kelime ya da cümle yaz."),
    ("ui.idle.hint2", "Turkish letters are optional: calisma finds çalışma.", "Türkçe karakter şart değil: calisma, çalışma'yı bulur."),
    ("ui.noresults", "No results for \"{q}\"", "\"{q}\" için sonuç yok"),
    ("ui.noresults.tip", "Try fewer or different words.", "Daha az ya da farklı kelimeler dene."),
    ("ui.open", "Open", "Aç"),
    ("ui.show_in_folder", "Show in folder", "Klasörde göster"),
    ("ui.copy_path", "Copy path", "Yolu kopyala"),
    ("ui.footer.files", "{n} files", "{n} dosya"),
    ("ui.footer.file_one", "1 file", "1 dosya"),
    ("ui.footer.folders", "{n} folders", "{n} klasör"),
    ("ui.footer.folder_one", "1 folder", "1 klasör"),
    ("ui.footer.semantic_on", "Semantic search on", "Anlam araması açık"),
    ("ui.footer.semantic_off", "Keyword search only", "Yalnızca kelime araması"),
    ("ui.reloading_model", "Loading semantic model…", "Anlam modeli yükleniyor…"),
    ("ui.clear", "Clear", "Temizle"),
    ("ui.model.title", "Semantic search model", "Anlamsal arama modeli"),
    ("ui.model.ready_desc", "Ready on disk (~60 MB). Runs offline on CPU.", "Diskte hazır (~60 MB). CPU üzerinde çevrimdışı çalışır."),
    ("ui.model.missing_desc", "Optional ~60 MB download to search by meaning, not only exact words.", "Yalnızca birebir kelimelerle değil anlamla da aramak için isteğe bağlı ~60 MB indirme."),
    ("ui.key.move", "move", "gezin"),
    ("ui.key.open", "open", "aç"),
    ("ui.key.clear", "clear", "temizle"),
    ("ui.key.settings", "settings", "ayarlar"),
    ("ui.feature.hybrid", "Keyword + meaning", "Kelime + anlam"),
    ("ui.feature.hybrid_desc", "Exact words and related ideas ranked together.", "Birebir kelimeler ve ilgili kavramlar birlikte sıralanır."),
    ("ui.feature.turkish", "Turkish-aware", "Türkçe uyumlu"),
    ("ui.feature.turkish_desc", "calisma finds çalışma and ÇALIŞMA.", "calisma yazınca çalışma ve ÇALIŞMA bulunur."),
    ("ui.feature.formats", "Docs & OCR", "Belge ve OCR"),
    ("ui.feature.formats_desc", "PDF, Word, RTF, HTML, text, and scanned images.", "PDF, Word, RTF, HTML, metin ve taranmış görseller."),
    ("ui.privacy_short", "100% local · offline", "%100 yerel · çevrimdışı"),
    ("ui.about.subtitle", "Local hybrid file content search", "Yerel hibrit dosya içeriği arama"),
    ("ui.empty.tip", "Tip: press Ctrl+, anytime for language, theme, and logs.", "İpucu: dil, tema ve günlükler için istediğiniz an Ctrl+, kullanın."),
    ("ui.removed", "Folder removed from the index.", "Klasör indeksten kaldırıldı."),
    ("ui.settings", "Settings", "Ayarlar"),
    ("ui.theme", "Appearance", "Görünüm"),
    ("ui.theme.system", "Follow Windows", "Windows'u izle"),
    ("ui.theme.light", "Light", "Açık"),
    ("ui.theme.dark", "Dark", "Koyu"),
    ("ui.update_available", "Version {v} is available", "Yeni sürüm {v} hazır"),
    ("ui.update_download", "Download", "İndir"),
    ("ui.updates", "Check for updates", "Güncellemeleri denetle"),
    ("ui.updates.hint", "Asks GitHub for the latest version number once a day. Nothing else is sent.", "GitHub'a günde bir kez en son sürüm numarasını sorar. Başka hiçbir şey gönderilmez."),
    ("ui.about", "About", "Hakkında"),
    ("ui.open_data", "Open data folder", "Veri klasörünü aç"),
    ("ui.open_log", "Open log", "Günlüğü aç"),
    ("ui.watching", "Index updated: {n} changes", "İndeks güncellendi: {n} değişiklik"),
    ("ui.stop", "Stop", "Durdur"),
    ("ui.stopping", "Stopping…", "Durduruluyor…"),
    ("ui.stopped", "Stopped — what was indexed so far is kept.", "Durduruldu — şimdiye kadar indekslenenler korundu."),
    ("ui.done", "Done — added {added}, updated {updated}, removed {removed}, errors {errors}", "Bitti — eklenen {added}, güncellenen {updated}, silinen {removed}, hata {errors}"),
    ("ui.error", "Error: {err}", "Hata: {err}"),
    ("ui.welcome.title", "Welcome to Seekr", "Seekr'a hoş geldiniz"),
    ("ui.welcome.text", "Choose the folders Seekr should search inside. Indexing runs in the background and you can add more folders later.", "Seekr'ın içinde arama yapacağı klasörleri seçin. İndeksleme arka planda çalışır, sonra istediğiniz kadar klasör ekleyebilirsiniz."),
    ("ui.welcome.other", "Other folder…", "Başka klasör…"),
    ("ui.welcome.start", "Start", "Başla"),
    ("ui.welcome.skip", "Skip", "Atla"),
    ("ui.folder.documents", "Documents", "Belgeler"),
    ("ui.folder.desktop", "Desktop", "Masaüstü"),
    ("ui.folder.downloads", "Downloads", "İndirilenler"),
    ("ui.folder.pictures", "Pictures (scanned with OCR, slower)", "Resimler (OCR ile taranır, daha yavaş)"),
    ("ui.no_folders_hint", "No folders yet. Click \"Add folder…\" below to choose what Seekr should search.", "Henüz klasör yok. Seekr'ın arayacağı klasörü seçmek için aşağıdaki \"Klasör ekle…\" düğmesine basın."),
    ("ui.no_folders_status", "Add a folder first: nothing is indexed yet.", "Önce bir klasör ekleyin: henüz hiçbir şey indekslenmedi."),
    ("ui.indexing_rebuilt", "Search model changed: rebuilding the index…", "Arama modeli değişti: indeks yeniden kuruluyor…"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_and_locations() {
        set_lang("tr");
        assert_eq!(t("cli.no_results", &[]), "Sonuç yok.");
        assert_eq!(t("ui.results", &[("n", "3")]), "3 sonuç");
        assert_eq!(format_location("p. 3"), "s. 3");
        assert_eq!(format_location("s. 3 (OCR)"), "s. 3 (OCR)");
        assert_eq!(format_via("keyword+semantic"), "kelime + anlam");
        set_lang("en");
        assert_eq!(format_location("s. 3"), "p. 3");
        assert_eq!(format_via("keyword"), "keyword");
        assert_eq!(format_location("custom"), "custom");
        assert_eq!(t("nope", &[]), "nope");
    }
}
