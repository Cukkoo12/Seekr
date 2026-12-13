# Bulucu

**Dosyalarınızın içinde arayan, tamamen yerel ve çevrimdışı çalışan masaüstü arama aracı** (Windows öncelikli).
Kelime araması (SQLite FTS5) ile anlam araması (çok dilli embedding) birleşir; PDF, Word, metin dosyaları ve
resimlerin (OCR) içini okur. Türkçe belgeler için tasarlandı.

![Bulucu ekran görüntüsü](docs/screenshot.png)

> *Local-first desktop search for the contents of your files: SQLite FTS5 keyword search + multilingual-e5-small
> semantic search (CPU only, ONNX), fused with Reciprocal Rank Fusion. Reads PDF, DOCX, text and images (OCR).
> Turkish-aware normalization. No cloud, no GPU.*

## Özellikler

- **Hibrit arama:** BM25 (FTS5) + kosinüs benzerliği, *Reciprocal Rank Fusion* ile birleştirilir; ağırlık ayarı gerekmez.
- **Türkçe'ye duyarlı:** `I/ı` – `İ/i` kuralları, `ç ğ ö ş ü` katlama. `calisma`, `ÇALIŞMA` ve `çalışma` aynı sonucu bulur;
  ön ek eşleşmesiyle `rapor` → `raporu`, `raporlarımız`.
- **Çok biçimli:** `.txt .md .csv .html .json` (UTF-8 / Windows-1254 / UTF-16 otomatik), `.docx` (tablolar dahil),
  `.pdf` (sayfa numarasıyla), resimler ve taranmış PDF sayfaları için OCR (RapidOCR, ONNX).
- **Yerel ve hafif:** GPU gerekmez; her şey tek bir SQLite dosyasında. Veriniz makinenizden çıkmaz
  (model indirme dışında ağ kullanılmaz).
- **Artımlı indeksleme:** yalnızca değişen dosyalar yeniden işlenir, silinenler indeksten düşer; bozuk dosya taramayı durdurmaz.
- **Arayüz + CLI:** PySide6 arayüzü ve `bulucu` komutu.

## Kurulum

**Windows:** [Releases](../../releases) sayfasından `Bulucu-Setup-<sürüm>.exe` dosyasını indirip çalıştırın.
İlk indekslemede anlamsal model (~120 MB) bir kez indirilir; indirilmezse uygulama yalnızca kelime araması yapar.

**Kaynaktan (Windows / Linux / macOS):**

```bash
git clone <bu-repo> && cd bulucu
pip install -e ".[gui,dev]"
bulucu model                      # anlamsal modeli indir (isteğe bağlı)
bulucu index ~/Belgeler           # klasörü indeksle
bulucu search "proje bütçesi"    # ara
python -m bulucu.ui.app           # arayüzü aç
```

## Mimari

```
 dosyalar ─► extract/ ─► textutil.chunk_text ─┬─► SQLite FTS5  (Türkçe katlanmış metin, BM25)
 (pdf, docx,  (OCR dahil)   (~180 kelime,     └─► vectors      (e5-small, 384 boyut, float32)
  txt, resim)                30 örtüşme)                              │
                                                                       ▼
        sorgu ─► fold + fts_query ──► anahtar kelime sıralaması ─┐
              └► "query: " + e5   ──► kosinüs sıralaması ────────┴─► RRF ─► sonuçlar
```

| Modül | Görev |
|---|---|
| `textutil.py` | Türkçe küçük harf/katlama, güvenli FTS sorgusu, parçalama |
| `extract/` | Biçime göre metin çıkarma; boş PDF sayfalarında OCR |
| `index/db.py` | SQLite şeması, FTS5, vektör deposu |
| `index/indexer.py` | Klasör tarama, mtime/boyut ile artımlı güncelleme |
| `embed/e5.py` | multilingual-e5-small (ONNX Runtime, CPU), `query:`/`passage:` önekleri |
| `search/hybrid.py` | RRF birleştirme, alıntı ve vurgu |
| `ui/app.py`, `cli.py` | Arayüz ve komut satırı |

**Tasarım kararları**
- Vektör araması `numpy` ile kaba kuvvet yapılır: kişisel ölçekte (yüz binlerce parça) milisaniyeler sürer ve ek bağımlılık gerektirmez.
- Türkçe için kök bulucu yerine *katlama + ön ek araması + anlamsal arama* kullanılır; ek zenginliğini son ikisi karşılar.
- Model ilk kullanımda indirilir; kurulum dosyası küçük kalır.

## Geliştirme

```bash
pip install -e ".[gui,dev]"
pytest -q && ruff check src tests
pyinstaller packaging/bulucu.spec          # dist/Bulucu/
iscc /DAppVersion=0.1.0 packaging/installer.iss   # Windows kurulum dosyası
```

`vX.Y.Z` etiketi atıldığında `.github/workflows/release.yml` Windows'ta test eder, derler ve kurulum dosyasını sürüm olarak yayımlar.

## Durum ve bilinen sınırlar

- Testler (`pytest`) sahte bir gömücüyle çalışır; **gerçek e5 modeliyle uçtan uca doğrulama** ve **Windows kurulum dosyası**
  henüz bir Windows makinesinde denenmedi (PyInstaller derlemesi Linux'ta doğrulandı).
- OCR motoru (RapidOCR) varsayılan modeli Çince/İngilizce ağırlıklıdır; `ç ğ ı ö ş ü` gibi harflerde hata yapabilir.
  Bunu aşmak için ASCII katlamalı arama zaten kullanılır; Latin/Türkçe tanıma modeline geçmek yol haritasındadır.
- Klasör izleme (watchdog) henüz arayüze bağlı değil; yeniden indeksleme elle tetiklenir.

## Yol haritası

- [ ] Klasör değişikliklerini canlı izleme
- [ ] Türkçe'ye uygun OCR modeli
- [ ] `.pptx`, `.xlsx`, `.epub` desteği
- [ ] sqlite-vec ile büyük arşivlerde ANN arama
- [ ] Arama değerlendirme seti (MRR / nDCG) ve model kıyaslaması

## Lisans

MIT — bkz. [LICENSE](LICENSE).
