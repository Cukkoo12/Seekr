from pathlib import Path

import docx
from reportlab.pdfgen import canvas

from bulucu.extract import extract, supported


def test_text_encodings(tmp_path):
    p = tmp_path / "a.txt"
    p.write_bytes("Çalışma ğüşiöç İI".encode("cp1254"))
    assert "Çalışma" in extract(p)[0][1]
    q = tmp_path / "b.txt"
    q.write_text("Öğrenci", encoding="utf-8-sig")
    assert extract(q)[0][1] == "Öğrenci"


def test_docx(tmp_path):
    p = tmp_path / "a.docx"
    d = docx.Document()
    d.add_paragraph("Bütçe rapor belgesi")
    t = d.add_table(rows=1, cols=2)
    t.rows[0].cells[0].text, t.rows[0].cells[1].text = "Ad", "Şükrü"
    d.save(p)
    text = extract(p)[0][1]
    assert "Bütçe rapor belgesi" in text and "Şükrü" in text


def test_pdf_pages(tmp_path):
    p = tmp_path / "a.pdf"
    c = canvas.Canvas(str(p))
    c.drawString(100, 750, "Birinci sayfa: merhaba dunya, bu satir yeterince uzun bir metindir.")
    c.showPage()
    c.drawString(100, 750, "Ikinci sayfa: yapay zeka ve arama motoru uzerine uzun bir metin.")
    c.save()
    pages = extract(p)
    assert [loc for loc, _ in pages] == ["s. 1", "s. 2"]
    assert "arama motoru" in pages[1][1]


def test_supported():
    assert supported(Path("x.PDF")) and not supported(Path("x.exe"))


def test_image_ocr(tmp_path):
    import pytest
    pytest.importorskip("rapidocr_onnxruntime")
    import glob

    from PIL import Image, ImageDraw, ImageFont
    fonts = glob.glob("/usr/share/fonts/**/Liberation*Sans-Regular.ttf", recursive=True) + \
        glob.glob("C:/Windows/Fonts/arial.ttf")
    if not fonts:
        pytest.skip("yazı tipi yok")
    im = Image.new("RGB", (900, 120), "white")
    ImageDraw.Draw(im).text((20, 30), "Butce raporu 2026", fill="black",
                            font=ImageFont.truetype(fonts[0], 40))
    p = tmp_path / "a.png"
    im.save(p)
    assert "raporu" in extract(p)[0][1].lower()
