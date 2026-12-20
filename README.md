<p align="center"><img src="docs/logo.png" alt="Seekr logo" width="120"></p>

# Seekr

**A local, offline desktop app that searches inside your files** (Windows). It combines keyword search
(SQLite FTS5) with semantic search (a small multilingual embedding model) and reads PDF, Word, text files and
images (OCR). Built to work well on Turkish documents. One small native program written in Rust.

**[English](#english) · [Türkçe](#türkçe)**

---

## English

![Seekr in action (English UI)](docs/demo-en.gif)

### Features

- **Hybrid search:** BM25 (FTS5) + cosine similarity, merged with *Reciprocal Rank Fusion* — no weight tuning needed.
- **Turkish-aware:** correct `I/ı` and `İ/i` handling and `ç ğ ö ş ü` folding, so `calisma`, `ÇALIŞMA` and `çalışma`
  return the same results. Prefix matching finds `rapor` → `raporu`, `raporlarımız`.
- **Many formats:** `.txt .md .csv .log .json` (UTF-8 / Windows-1254 / UTF-16 auto-detected), `.html .htm`, `.rtf`,
  `.docx` (tables, headers, footers and footnotes included), `.pdf` (with page numbers), and images
  (`.png .jpg .jpeg .bmp .tif .tiff .webp`) plus scanned PDF pages via OCR (the built-in Windows OCR engine, which reads
  Turkish letters well; it needs an OCR language installed, Turkish Windows has it).
- **Local and light:** CPU only, no GPU; everything lives in a single SQLite file. Your data never leaves your machine.
  The installer is small; the optional ~60 MB model is downloaded once from Hugging Face (also possible from the installer; GitHub is the backup source).
- **Always up to date:** Seekr watches your folders and re-reads files as they change; changes made while it was closed are picked up at the next start.
- **Relevant results only:** semantic matches below a calibrated similarity are hidden, so you see a few good results instead of 50 weak ones (measured with `cargo run --release --example eval_relevance`).
- **Quiet, keyboard-friendly interface:** passages first, files second; light and dark follow Windows. `↑` `↓` move, `Enter` opens, `Esc` clears, `Ctrl+,` opens Settings; right-click for *Show in folder*.
- **English / Türkçe:** the interface and command line follow your Windows language; switch it in **Settings** (`Ctrl+,`).

### Install

Download `Seekr-Setup-<version>.exe` from the [Releases](../../releases) page and run it (no admin rights needed).
On first start Seekr suggests your Documents, Desktop and Downloads folders; pick what to search and press **Start**.
Use **Download model** (or tick the box in the installer) once to enable semantic search; without the model Seekr
falls back to keyword search only.

### Command line

The same executable is the command line tool (`Seekr.exe` in the install folder):

```powershell
Seekr.exe model                      # download the semantic model (optional)
Seekr.exe index C:\Users\me\Documents
Seekr.exe search "project budget"
Seekr.exe stats
Seekr.exe --lang en search "report"  # --lang tr | en, or the SEEKR_LANG environment variable
```

Started from a terminal it prints to that terminal (use `Start-Process -Wait` if a script needs to wait for it).

### Architecture

```
 files ──► extract ──► chunk ──► SQLite (FTS5 + vectors) ──► hybrid search ──► egui window / CLI
 (pdf, docx,  (Windows OCR)  (~180 words,    └─► e5-small embeddings (ONNX Runtime, 384-dim)
  txt, images)               30 overlap)
```

| Module | Role |
|---|---|
| `src/textutil.rs` | Turkish folding, FTS query building, chunking, snippets and highlights |
| `src/db.rs` | SQLite schema (files, chunks, FTS5, vectors), BM25 and cosine search |
| `src/embed.rs` | multilingual-e5-small with a Turkish/English vocabulary (ONNX Runtime; MIT, derived from `intfloat/multilingual-e5-small`), checksum-verified download |
| `src/extract/` | Text extraction per format; Windows OCR for images and scanned PDF pages |
| `src/indexer.rs`, `src/search.rs` | Incremental indexing and Reciprocal Rank Fusion |
| `src/bin/gui.rs`, `src/cli.rs` | Desktop window (egui) and command line |

### Development

```powershell
cargo test                  # needs the Rust toolchain (MSVC) on Windows
cargo build --release       # target\release\Seekr.exe
```

`onnxruntime.dll` must sit next to `Seekr.exe` (CI takes it from the `onnxruntime` PyPI wheel; the installer ships it).
Pushing a `vX.Y.Z` tag runs `.github/workflows/release.yml`, which tests, builds, installs and self-checks the Windows
installer and publishes it as a release. `tools/` holds the Python helper scripts for the model and the logo.

### Privacy

Everything stays on your computer. The only network traffic is the one-time model download and, unless you switch it off in
**Settings**, one small request per day to GitHub asking for the latest version number. A log with technical messages (never
file contents) is kept in `%LOCALAPPDATA%\Seekr\seekr.log`; **Settings → About** opens it.

### Code signing

Release builds are signed automatically when the repository has the secrets `WINDOWS_CERT_PFX_BASE64` (a base64-encoded code-signing
certificate) and `WINDOWS_CERT_PASSWORD`. Without them the installer is unsigned and Windows shows an "unknown publisher" warning.

### Status and known limitations

- Scanned PDFs: pages without a readable text layer are rendered with the built-in Windows PDF renderer (`Windows.Data.Pdf`) and OCR'd; if rendering returns nothing, embedded JPEG and raw 8-bit RGB/gray page images are tried as a fallback (CCITT/JBIG2/JPEG 2000 fallbacks are skipped).
- OCR needs the Windows OCR language pack of the document's language. Without any OCR language, images are skipped (and picked up automatically once a language pack is installed).
- Uninstalling removes the downloaded model; your index, settings and log under `%LOCALAPPDATA%\Seekr` are kept.
- CI checks the installer up to the silent install and self-test; the installer's download page needs a manual check.

### License

MIT — see [LICENSE](LICENSE).

---

## Türkçe

![Seekr çalışırken (Türkçe arayüz)](docs/demo-tr.gif)

**Dosyalarınızın içinde arayan, tamamen yerel ve çevrimdışı çalışan masaüstü arama aracı** (Windows).
Kelime araması (SQLite FTS5) ile anlam araması (çok dilli embedding) birleşir; PDF, Word, metin dosyaları ve
resimlerin (OCR) içini okur. Türkçe belgeler için tasarlandı. Rust ile yazılmış tek, küçük bir yerel program.

### Özellikler

- **Hibrit arama:** BM25 (FTS5) + kosinüs benzerliği, *Reciprocal Rank Fusion* ile birleştirilir; ağırlık ayarı gerekmez.
- **Türkçe'ye duyarlı:** `I/ı` – `İ/i` kuralları, `ç ğ ö ş ü` katlama. `calisma`, `ÇALIŞMA` ve `çalışma` aynı sonucu bulur;
  ön ek eşleşmesiyle `rapor` → `raporu`, `raporlarımız`.
- **Çok biçimli:** `.txt .md .csv .log .json` (UTF-8 / Windows-1254 / UTF-16 otomatik), `.html .htm`, `.rtf`, `.docx`
  (tablolar, üstbilgi/altbilgi ve dipnotlar dahil), `.pdf` (sayfa numarasıyla), resimler (`.png .jpg .jpeg .bmp .tif .tiff .webp`)
  ve taranmış PDF sayfaları için OCR (Windows'un yerleşik OCR motoru, Türkçe harfleri iyi okur; bir OCR dil paketi gerekir, Türkçe Windows'ta vardır).
- **Yerel ve hafif:** yalnızca CPU; her şey tek bir SQLite dosyasında. Verileriniz bilgisayarınızdan çıkmaz.
  Kurulum dosyası küçüktür; isteğe bağlı ~60 MB'lık model bir kez Hugging Face'ten indirilir (kurulumdan da indirilebilir; GitHub yedek kaynaktır).
- **Hep güncel:** Seekr klasörlerini izler ve dosyalar değişince yeniden okur; kapalıyken yapılan değişiklikler bir sonraki açılışta alınır.
- **Yalnızca alakalı sonuçlar:** belli bir benzerliğin altındaki anlam eşleşmeleri gizlenir; 50 zayıf sonuç yerine birkaç iyi sonuç görürsünüz (`cargo run --release --example eval_relevance` ile ölçüldü).
- **Sakin, klavye dostu arayüz:** önce alıntı, sonra dosya; açık/koyu tema Windows'u izler. `↑` `↓` gezinir, `Enter` açar, `Esc` temizler, `Ctrl+,` Ayarlar'ı açar; sağ tık ile *Klasörde göster*.
- **English / Türkçe:** arayüz ve komut satırı Windows diline uyar; **Ayarlar** (`Ctrl+,`) panelinden değiştirilir.

### Kurulum

[Releases](../../releases) sayfasından `Seekr-Setup-<sürüm>.exe` dosyasını indirip çalıştırın (yönetici izni gerekmez).
İlk açılışta Seekr Belgeler, Masaüstü ve İndirilenler klasörlerini önerir; aranacakları seçip **Başla**'ya basın.
Anlamsal aramayı açmak için bir kez **Modeli indir**'e basın (ya da kurulumda kutuyu işaretleyin); model yoksa
yalnızca kelime araması yapılır.

### Komut satırı

Aynı program komut satırı aracıdır (kurulum klasöründeki `Seekr.exe`):

```powershell
Seekr.exe model                      # anlamsal modeli indir (isteğe bağlı)
Seekr.exe index C:\Users\ben\Belgeler
Seekr.exe search "proje bütçesi"
Seekr.exe stats
Seekr.exe --lang tr search "rapor"   # --lang tr | en veya SEEKR_LANG ortam değişkeni
```

### Geliştirme

```powershell
cargo test
cargo build --release       # target\release\Seekr.exe (yanında onnxruntime.dll gerekir)
```

Mimari, modüller ve bilinen sınırlar için yukarıdaki İngilizce bölüme bakın.

### Lisans

MIT — bkz. [LICENSE](LICENSE).
