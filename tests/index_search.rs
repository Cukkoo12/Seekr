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

/// Embedder whose vectors are chosen by hand so cosine similarities are known exactly.
struct Fixed;

impl Embedder for Fixed {
    fn model_id(&self) -> &str {
        "fixed"
    }
    fn embed_passages(&mut self, _: &[String]) -> Result<Vec<Vec<f32>>, seekr::embed::BoxError> {
        Ok(vec![])
    }
    fn embed_query(&mut self, _: &str) -> Result<Vec<f32>, seekr::embed::BoxError> {
        Ok(vec![1.0, 0.0])
    }
}

fn unit_at(cos: f32) -> Vec<f32> {
    vec![cos, (1.0 - cos * cos).sqrt()]
}

#[test]
fn weak_semantic_matches_are_not_shown() {
    let mut store = Store::memory().unwrap();
    for (name, cos) in [("best", 0.95f32), ("close", 0.93), ("gap", 0.88), ("floor", 0.75)] {
        store.add_file(name, 1.0, 1, "txt", &[(String::new(), format!("belge {name} içeriği"))], Some(&[unit_at(cos)])).unwrap();
    }
    let hits = search(&mut store, Some(&mut Fixed), "anlamsal sorgu", 10).unwrap();
    let names: Vec<&str> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(names, vec!["best", "close"], "0.88 is >0.04 below the best match, 0.75 is under the floor");
    // a keyword match is always kept, whatever its cosine
    let hits = search(&mut store, Some(&mut Fixed), "floor", 10).unwrap();
    assert!(hits.iter().any(|h| h.path == "floor"));
}

#[test]
fn watcher_reports_changes_and_they_can_be_applied() {
    use seekr::indexer::apply_changes;
    use seekr::watch::FolderWatcher;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    let dir = std::env::temp_dir().join(format!("seekr-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let seen: Arc<Mutex<Vec<std::path::PathBuf>>> = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    let watcher = FolderWatcher::spawn(Duration::from_millis(400), move |batch| sink.lock().unwrap().extend(batch));
    watcher.set_folders(vec![dir.clone()]);
    std::thread::sleep(Duration::from_millis(500));

    let file = write(&dir, "yeni.txt", "Yeni eklenen belge: gece yarısı toplantısı");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !seen.lock().unwrap().iter().any(|p| p.ends_with("yeni.txt")) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(seen.lock().unwrap().iter().any(|p| p.ends_with("yeni.txt")), "the watcher never reported the new file");

    // applying the batch makes the file searchable, without a full scan
    let mut store = Store::memory().unwrap();
    store.ensure_extractor(seekr::EXTRACTOR_VERSION).unwrap();
    let rep = apply_changes(&mut store, None, &[dir.clone()], &[file.clone()], &mut |_, _| {});
    assert_eq!(rep.added, 1);
    assert_eq!(search(&mut store, None, "gece yarısı", 5).unwrap().len(), 1);
    std::fs::remove_file(&file).unwrap();
    let rep = apply_changes(&mut store, None, &[dir.clone()], &[file], &mut |_, _| {});
    assert_eq!(rep.removed, 1);
    assert!(search(&mut store, None, "gece yarısı", 5).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

struct FailingEmbedder;

impl Embedder for FailingEmbedder {
    fn model_id(&self) -> &str {
        "failing-model"
    }
    fn ensure_ready(&mut self) -> Result<(), seekr::embed::BoxError> {
        Err("corrupt model".into())
    }
    fn embed_passages(&mut self, _: &[String]) -> Result<Vec<Vec<f32>>, seekr::embed::BoxError> {
        Err("should not be called".into())
    }
    fn embed_query(&mut self, _: &str) -> Result<Vec<f32>, seekr::embed::BoxError> {
        Err("should not be called".into())
    }
}

#[test]
fn failing_embedder_keeps_existing_keyword_index() {
    let dir = std::env::temp_dir().join(format!("seekr-fail-emb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir, "note.txt", "Önemli proje bütçe belgesi.");
    let mut store = Store::memory().unwrap();
    assert_eq!(index(&mut store, None, &[dir.clone()]).added, 1);

    let mut bad = FailingEmbedder;
    let r = index_paths(&mut store, Some(&mut bad), &[dir.clone()], &mut |_, _| {}, true, None);
    assert!(!r.rebuilt, "a broken model must not reset a working keyword index");
    assert!(!r.errors.is_empty());
    assert_eq!(search(&mut store, None, "butce", 5).unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_file_is_recorded_and_skipped_on_rescan() {
    let dir = std::env::temp_dir().join(format!("seekr-empty-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write(&dir, "empty.txt", "   \n\t  ");
    let mut store = Store::memory().unwrap();
    let r1 = index(&mut store, None, &[dir.clone()]);
    assert_eq!((r1.added, r1.skipped), (0, 1));
    assert_eq!(store.stats().unwrap().files, 1);
    assert_eq!(store.stats().unwrap().chunks, 0);

    let mut indexed_calls = 0usize;
    let r2 = index_paths(
        &mut store,
        None,
        &[dir.clone()],
        &mut |_, indexing| {
            if indexing {
                indexed_calls += 1;
            }
        },
        true,
        None,
    );
    assert_eq!(indexed_calls, 0, "empty file must not be re-read when unchanged");
    assert_eq!(r2.skipped, 1);
    let _ = std::fs::remove_dir_all(&dir);
}
