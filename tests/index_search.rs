use seekr::db::Store;
use seekr::embed::{Embedder, HashEmbedder};
use seekr::indexer::index_paths;
use seekr::search::search;
use std::path::PathBuf;

fn write(dir: &std::path::Path, name: &str, text: &str) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, text).unwrap();
    p
}

fn index(store: &mut Store, emb: Option<&mut HashEmbedder>, roots: &[PathBuf]) -> seekr::indexer::Report {
    index_paths(store, emb.map(|e| e as &mut dyn Embedder), roots, &mut |_, _| {}, true, None)
}

#[test]
fn incremental_indexing_and_turkish_search() {
    let dir = std::env::temp_dir().join(format!("seekr-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir, "a.txt", "Proje bütçe raporu için sunum hazırlayın.");
    write(&dir, "b.txt", "İstanbul'da hava bugün güneşli.");
    write(&dir, "bad.pdf", "not a pdf");
    write(&dir, "x.exe", "zz");
    let mut store = Store::memory().unwrap();
    let mut emb = HashEmbedder { dim: 64 };
    let roots = vec![dir.clone()];

    let r = index(&mut store, Some(&mut emb), &roots);
    assert_eq!((r.added, r.updated, r.removed), (2, 0, 0));
    assert_eq!(r.errors.len(), 1, "the broken pdf is reported, not fatal: {:?}", r.errors);

    let r = index(&mut store, Some(&mut emb), &roots);
    assert_eq!(r.added, 0);
    assert!(r.skipped >= 2, "unchanged files are skipped");

    for q in ["BUTCE raporu", "bütçe", "ISTANBUL"] {
        let hits = search(&mut store, None, q, 5).unwrap();
        assert_eq!(hits.len(), 1, "{q}");
    }
    let hits = search(&mut store, Some(&mut emb), "sunum hazırlayın", 5).unwrap();
    assert!(hits[0].path.ends_with("a.txt") && hits[0].via.contains("keyword"));

    std::fs::remove_file(dir.join("b.txt")).unwrap();
    assert_eq!(index(&mut store, Some(&mut emb), &roots).removed, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prune_does_not_touch_sibling_folders() {
    let base = std::env::temp_dir().join(format!("seekr-sib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (a, ab) = (base.join("a"), base.join("ab"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&ab).unwrap();
    write(&a, "x.txt", "alpha centauri");
    write(&ab, "y.txt", "beta version");
    let mut store = Store::memory().unwrap();
    index(&mut store, None, &[a.clone(), ab.clone()]);
    let r = index(&mut store, None, &[a.clone()]); // rescanning only "a" must keep "ab"
    assert_eq!(r.removed, 0);
    assert_eq!(store.stats().unwrap().files, 2);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn model_change_rebuilds_the_index() {
    let dir = std::env::temp_dir().join(format!("seekr-model-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir, "a.txt", "Merhaba dünya");
    let mut store = Store::memory().unwrap();
    assert_eq!(index(&mut store, None, &[dir.clone()]).added, 1); // keyword-only, no vectors
    assert_eq!(store.stats().unwrap().vectors, 0);

    let mut emb = HashEmbedder { dim: 32 };
    let r = index(&mut store, Some(&mut emb), &[dir.clone()]); // a model appears: full rebuild
    assert!(r.rebuilt && r.added == 1);
    let s = store.stats().unwrap();
    assert!(s.vectors == s.chunks && s.chunks > 0);
    assert!(!index(&mut store, Some(&mut emb), &[dir.clone()]).rebuilt); // same model: nothing to redo
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ocr_reads_turkish_text_when_windows_ocr_is_present() {
    use seekr::extract::ocr;
    if !ocr::available() {
        return; // no OCR language on this machine
    }
    // A tiny 1x1 white PNG must at least decode and return (possibly empty) text without error.
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41,
        0x54, 0x08, 0xD7, 0x63, 0xF8, 0xFF, 0xFF, 0x3F, 0x00, 0x05, 0xFE, 0x02, 0xFE, 0xDC, 0xCC, 0x59, 0xE7, 0x00, 0x00, 0x00,
        0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    assert!(ocr::ocr_image_bytes(png).is_ok());
}

#[test]
fn removing_a_folder_drops_only_its_files() {
    let base = std::env::temp_dir().join(format!("seekr-rm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let (a, ab) = (base.join("a"), base.join("ab"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&ab).unwrap();
    write(&a, "x.txt", "alpha centauri");
    write(&ab, "y.txt", "beta version");
    let mut store = Store::memory().unwrap();
    index(&mut store, None, &[a.clone(), ab.clone()]);
    assert_eq!(store.remove_under(&a.to_string_lossy()).unwrap(), 1);
    assert_eq!(store.stats().unwrap().files, 1);
    assert!(search(&mut store, None, "beta", 5).unwrap().len() == 1);
    assert!(search(&mut store, None, "alpha", 5).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn html_is_indexed_as_text_not_markup() {
    let dir = std::env::temp_dir().join(format!("seekr-html-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write(
        &dir,
        "page.html",
        "<!DOCTYPE html><html><head><title>Flamingo</title><style>.x{color:red}</style><script>var telefonKodu=1;</script></head>\
         <body><p>Telefon numaranızı güncelleyin.</p></body></html>",
    );
    let mut store = Store::memory().unwrap();
    index(&mut store, None, &[dir.clone()]);
    let hits = search(&mut store, None, "telefon", 5).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(!hits[0].snippet.contains('<') && !hits[0].snippet.contains("DOCTYPE"), "{}", hits[0].snippet);
    assert!(search(&mut store, None, "telefonKodu", 5).unwrap().is_empty(), "script content must not be indexed");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn debris_chunks_are_not_indexed() {
    let pairs = vec![(String::new(), "› ü".to_string()), (String::new(), "Å".to_string()), (String::new(), "Bu gerçek bir cümledir.".to_string())];
    let chunks = seekr::chunk_pairs(&pairs);
    assert_eq!(chunks.len(), 1);
    assert!(chunks[0].1.contains("gerçek"));
}

#[test]
fn extractor_version_change_rebuilds_the_index() {
    let mut store = Store::memory().unwrap();
    assert!(!store.ensure_extractor("1").unwrap());
    store.add_file("a.txt", 1.0, 1, "txt", &[(String::new(), "merhaba dünya".into())], None).unwrap();
    assert!(!store.ensure_extractor("1").unwrap());
    assert!(store.ensure_extractor("2").unwrap()); // old rows may hold text the new extractor reads differently
    assert_eq!(store.stats().unwrap().files, 0);
}
