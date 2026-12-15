"""Generate the Seekr logo: docs/logo.png, assets/icon.png and assets/seekr.ico (needs Pillow)."""
from __future__ import annotations

from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
N = 2048  # draw large, then downsample for smooth edges


def gradient(size: int) -> Image.Image:
    top, bottom = (24, 70, 160), (14, 165, 190)  # deep blue -> teal
    img = Image.new("RGB", (size, size))
    px = img.load()
    for y in range(size):
        for x in range(size):
            t = (0.65 * y + 0.35 * x) / size
            px[x, y] = tuple(int(a + (b - a) * t) for a, b in zip(top, bottom))
    return img


def make() -> Image.Image:
    base = gradient(N).convert("RGBA")
    mask = Image.new("L", (N, N), 0)
    ImageDraw.Draw(mask).rounded_rectangle((0, 0, N - 1, N - 1), radius=int(N * 0.22), fill=255)
    base.putalpha(mask)
    def layer(draw_fn) -> None:
        nonlocal base
        ov = Image.new("RGBA", (N, N), (0, 0, 0, 0))
        draw_fn(ImageDraw.Draw(ov))
        base = Image.alpha_composite(base, ov)  # real alpha blending, not overwriting

    white = (255, 255, 255, 255)
    cx, cy, r = int(N * 0.44), int(N * 0.44), int(N * 0.25)
    ring = int(N * 0.065)
    hw = int(N * 0.085)
    hx0, hy0 = cx + int(r * 0.80), cy + int(r * 0.80)
    hx1, hy1 = int(N * 0.80), int(N * 0.80)

    def handle(d):
        d.line((hx0, hy0, hx1, hy1), fill=white, width=hw)
        for x, y in ((hx0, hy0), (hx1, hy1)):  # round caps
            d.ellipse((x - hw // 2, y - hw // 2, x + hw // 2, y + hw // 2), fill=white)

    def lens(d):
        d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=(255, 255, 255, 40))
        d.ellipse((cx - r, cy - r, cx + r, cy + r), outline=white, width=ring)

    def lines(d):  # "text lines" inside the lens = searching inside files
        lw, lh = int(r * 0.95), int(N * 0.030)
        x0 = cx - lw // 2
        for i, frac in enumerate((1.0, 0.70, 0.88)):
            y = cy - int(r * 0.34) + i * int(r * 0.34)
            d.rounded_rectangle((x0, y, x0 + int(lw * frac), y + lh), radius=lh // 2, fill=(255, 255, 255, 235))

    for fn in (handle, lens, lines):
        layer(fn)
    return base.resize((1024, 1024), Image.LANCZOS)


def wizard_images(logo: Image.Image) -> None:
    """Inno Setup wizard sidebar (164x314) and small corner image (55x55)."""
    from PIL import ImageFont

    side = gradient(314).crop((0, 0, 164, 314))
    big = logo.resize((128, 128), Image.LANCZOS)
    side.paste(big, (18, 40), big)
    d = ImageDraw.Draw(side)
    for path in ("C:/Windows/Fonts/segoeuib.ttf", "C:/Windows/Fonts/arialbd.ttf"):
        try:
            font = ImageFont.truetype(path, 30)
            break
        except OSError:
            font = ImageFont.load_default()
    d.text((82, 200), "Seekr", fill="white", font=font, anchor="mm")
    side.save(ROOT / "assets" / "wizard.bmp", "BMP")
    small = Image.new("RGB", (55, 55), "white")
    ic = logo.resize((55, 55), Image.LANCZOS)
    small.paste(ic, (0, 0), ic)
    small.save(ROOT / "assets" / "wizard-small.bmp", "BMP")


if __name__ == "__main__":
    logo = make()
    wizard_images(logo)
    logo.save(ROOT / "docs" / "logo.png")
    logo.resize((256, 256), Image.LANCZOS).save(ROOT / "assets" / "icon.png")
    sizes = [(s, s) for s in (16, 24, 32, 48, 64, 128, 256)]
    logo.save(ROOT / "assets" / "seekr.ico", sizes=sizes)
    print("logo written")
