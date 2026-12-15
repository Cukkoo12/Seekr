# Seekr

**A local, offline desktop app that searches inside your files** (Windows first). It combines keyword search
(SQLite FTS5) with semantic search (a small multilingual embedding model) and reads PDF, Word, text files and
images (OCR). Built to work well on Turkish documents.

**[English](#english) · [Türkçe](#türkçe)**

---

## English

![Seekr screenshot (English UI)](docs/screenshot-en.png)

### Features

- **Hybrid search:** BM25 (FTS5) + cosine similarity, merged with *Reciprocal Rank Fusion* — no weight tuning needed.
- **Turkish-aware:** correct `I/ı` and `İ/i` handling and `ç ğ ö ş ü` folding, so `calisma`, `ÇALIŞMA` and `çalışma`
  return the same results. Prefix matching finds `rapor` → `raporu`, `raporlarımız`.
- **Many formats:** `.txt .md .csv .html .json` (UTF-8 / Windows-1254 / UTF-16 auto-detected), `.docx` (tables included),
  `.pdf` (with page numbers), images and scanned PDF pages via OCR (RapidOCR, ONNX).
- **Local and light:** CPU only, no GPU; everything lives in a single SQLite file. Your data never leaves your machine
  (the only network use is the one-time model download).
- **Incremental indexing:** only changed files are reprocessed, deleted files are dropped, and a corrupt file never aborts a scan.
- **GUI + CLI:** a PySide6 desktop app and a `seekr` command.

### Install

**Windows:** download `Seekr-Setup-<version>.exe` from the [Releases](../../releases) page and run it.
The semantic model (~60 MB) is downloaded once on first indexing (or with the **Download model** button); without it the app falls back to keyword search only.

**From source (Windows / Linux / macOS):**

```bash
git clone <this-repo> && cd seekr
pip install -e ".[gui,dev]"
seekr model                       # download the semantic model (optional)
seekr index ~/Documents           # index a folder
seekr search "project budget report"
python -m seekr.ui.app            # launch the GUI
```

### Architecture

```
 files ─► extract/ ─► textutil.chunk_text ─┬─► SQLite FTS5  (Turkish-folded text, BM25)
 (pdf, docx, (incl. OCR)   (~180 words,    └─► vectors      (e5-small, 384-dim, float32)
  txt, images)              30 overlap)                              │
                                                                     ▼
       query ─► fold + fts_query ──► keyword ranking ───────┐
             └► "query: " + e5   ──► cosine ranking ────────┴─► RRF ─► results
```

| Module | Role |
|---|---|
| `textutil.py` | Turkish lowercasing/folding, safe FTS queries, chunking |
| `extract/` | Per-format text extraction; OCR for empty PDF pages |
| `index/db.py` | SQLite schema, FTS5, vector store |
| `index/indexer.py` | Folder walk, incremental updates by mtime/size |
| `embed/e5.py` | multilingual-e5-small, vocabulary pruned to Turkish/English (ONNX Runtime, CPU; MIT, derived from `intfloat/multilingual-e5-small`; rebuilt with `tools/prune_e5_vocab.py`) with `query:`/`passage:` prefixes |
| `search/hybrid.py` | RRF fusion, excerpts and highlighting |
| `ui/app.py`, `cli.py` | GUI and command line |

**Design decisions**
- Vector search is brute-force `numpy`: at personal scale (hundreds of thousands of chunks) it takes milliseconds and adds no dependency.
- Instead of a Turkish stemmer, Seekr uses *folding + prefix search + semantic search*; the last two cover Turkish suffixes.
- The model is downloaded on first use, which keeps the installer small.

### Development

```bash
pip install -e ".[gui,dev]"
pytest -q && ruff check src tests
pyinstaller packaging/seekr.spec                    # dist/Seekr/
iscc /DAppVersion=0.1.0 packaging/installer.iss     # Windows installer
```

Pushing a `vX.Y.Z` tag runs `.github/workflows/release.yml`, which tests, builds and publishes the Windows installer as a release.

### Status and known limitations

- Tests run against a fake embedder. **End-to-end verification with the real e5 model** and **running the installer on a clean
  Windows machine** have not been done yet (the PyInstaller build was verified on Linux, the Windows installer is produced by CI).
- RapidOCR's default model is Chinese/English-oriented and may misread `ç ğ ı ö ş ü`. ASCII-folded search mitigates this;
  switching to a Latin/Turkish recognition model is on the roadmap.
- Folder watching (watchdog) is not wired into the GUI yet; re-indexing is manual.
- The UI and CLI are bilingual (English / Türkçe). The language is auto-detected from your system; override it with the **Language** menu, `seekr --lang tr|en ...` or the `SEEKR_LANG` environment variable.

### Roadmap

- [ ] Live folder watching
- [ ] A Turkish-capable OCR model
- [ ] `.pptx`, `.xlsx`, `.epub` support
- [ ] sqlite-vec for approximate search on large archives
- [ ] Evaluation set (MRR / nDCG) and model comparison
- [x] English / Turkish UI and CLI messages

### License

MIT — see [LICENSE](LICENSE).

---

## Türkçe

![Seekr ekran görüntüsü (Türkçe arayüz)](docs/screenshot-tr.png)

**Dosyalarınızın içinde arayan, tamamen yerel ve çevrimdışı çalışan masaüstü arama aracı** (Windows öncelikli).
Kelime araması (SQLite FTS5) ile anlam araması (çok dilli embedding) birleşir; PDF, Word, metin dosyaları ve
resimlerin (OCR) içini okur. Türkçe belgeler için tasarlandı.

### Özellikler

- **Hibrit arama:** BM25 (FTS5) + kosinüs benzerliği, *Reciprocal Rank Fusion* ile birleştirilir; ağırlık ayarı gerekmez.
- **Türkçe'ye duyarlı:** `I/ı` – `İ/i` kuralları, `ç ğ ö ş ü` katlama. `calisma`, `ÇALIŞMA` ve `çalışma` aynı sonucu bulur;
  ön ek eşleşmesiyle `rapor` → `raporu`, `raporlarımız`.
- **Çok biçimli:** `.txt .md .csv .html .json` (UTF-8 / Windows-1254 / UTF-16 otomatik), `.docx` (tablolar dahil),
  `.pdf` (sayfa numarasıyla), resimler ve taranmış PDF sayfaları için OCR (RapidOCR, ONNX).
- **Yerel ve hafif:** GPU gerekmez; her şey tek bir SQLite dosyasında. Veriniz makinenizden çıkmaz
  (model indirme dışında ağ kullanılmaz).
- **Artımlı indeksleme:** yalnızca değişen dosyalar yeniden işlenir, silinenler indeksten düşer; bozuk dosya taramayı durdurmaz.
- **Arayüz + CLI:** PySide6 arayüzü ve `seekr` komutu.

### Kurulum

**Windows:** [Releases](../../releases) sayfasından `Seekr-Setup-<sürüm>.exe` dosyasını indirip çalıştırın.
İlk indekslemede (ya da **Modeli indir** düğmesiyle) anlamsal model (~60 MB) bir kez indirilir; indirilmezse uygulama yalnızca kelime araması yapar.

**Kaynaktan (Windows / Linux / macOS):**

```bash
git clone <bu-repo> && cd seekr
pip install -e ".[gui,dev]"
seekr model                       # anlamsal modeli indir (isteğe bağlı)
seekr index ~/Belgeler            # klasörü indeksle
seekr search "proje bütçesi"       # ara
python -m seekr.ui.app            # arayüzü aç
```

### Mimari ve geliştirme

Mimari şeması, modül tablosu ve geliştirme komutları yukarıdaki İngilizce bölümde. Kısaca: belgeler metne çevrilip
~180 kelimelik parçalara bölünür; her parça hem FTS5'e (Türkçe katlanmış metin) hem de e5-small vektörü olarak saklanır.
Sorgu iki yoldan sıralanır ve RRF ile birleştirilir. Kök bulucu yerine *katlama + ön ek araması + anlamsal arama* kullanılır.

### Durum ve bilinen sınırlar

- Testler sahte bir gömücüyle çalışır; **gerçek e5 modeliyle uçtan uca doğrulama** ve **kurulum dosyasının temiz bir
  Windows makinesinde denenmesi** henüz yapılmadı.
- OCR motorunun (RapidOCR) varsayılan modeli Çince/İngilizce ağırlıklıdır; `ç ğ ı ö ş ü` harflerinde hata yapabilir.
  ASCII katlamalı arama bunu kısmen telafi eder; Türkçe'ye uygun modele geçmek yol haritasında.
- Klasör izleme henüz arayüze bağlı değil; yeniden indeksleme elle tetiklenir.
- Arayüz ve komut satırı çift dillidir (English / Türkçe). Dil sistemden otomatik algılanır; **Dil** menüsü, `seekr --lang tr|en ...` veya `SEEKR_LANG` ortam değişkeniyle değiştirilebilir.

### Lisans

MIT — bkz. [LICENSE](LICENSE).
