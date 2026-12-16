"""在 target/wic 下生成固定的测试图片。只依赖 Pillow。"""
from pathlib import Path
from random import Random
from struct import pack

from PIL import Image, ImageDraw


ROOT = Path(__file__).resolve().parents[2] / "target" / "wic" / "fixtures"


def scene(index, size):
    rng = Random(20261216 + index)
    width, height = size
    canvas = Image.new("RGB", size)
    draw = ImageDraw.Draw(canvas)
    for y in range(height):
        r = (20 + 12 * index + y * 180 // height) % 256
        draw.line((0, y, width, y), (r, 74 + y * 160 // height, 168 + y * 68 // height))
    x, y, radius = width * (index + 1) // 10, height // 4, width // 15
    draw.ellipse((x - radius, y - radius, x + radius, y + radius), (255, 240, 189))
    for layer in range(7):
        y = height * (42 + layer * 9) // 100
        points = [(x, y + rng.randrange(-110, 110)) for x in range(0, width, 140)]
        points += [(width, y), (width, height), (0, height)]
        draw.polygon(points, (105 - layer * 14, 134 - layer * 13, 149 - layer * 17))
    # 多种空间频率的纹理可避免纯色图过度压缩。
    for divisor, weight in [(12, 0.12), (3, 0.035)]:
        tile = (width // divisor, height // divisor)
        noise = Image.frombytes("L", tile, rng.randbytes(tile[0] * tile[1]))
        canvas = Image.blend(canvas, noise.resize(size).convert("RGB"), weight)
    return canvas


def generate():
    ROOT.mkdir(parents=True, exist_ok=True)
    for folder, color in [("a", "red"), ("b", "blue")]:
        (ROOT / folder).mkdir(exist_ok=True)
        Image.new("RGB", (20, 10), color).save(ROOT / folder / "same.png")
    alpha = Image.new("RGBA", (2, 2))
    alpha.putdata([(255, 0, 0, 255), (0, 255, 0, 128), (0, 0, 255, 0), (0, 0, 0, 255)])
    alpha.save(ROOT / "透明.png")
    (ROOT / "corrupt.jpg").write_bytes(b"broken image")
    (ROOT / "oversize.bmp").write_bytes(
        pack("<2sIII", b"BM", 54, 0, 54)
        + pack("<IiiHHIIIIII", 40, 50000, 50000, 1, 24, 0, 0, 0, 0, 0, 0)
    )
    for i in range(8):
        frame = scene(i, (4032, 3024))
        frame.save(ROOT / f"{i}.jpg", quality=90)
        frame.save(ROOT / f"{i}.png", compress_level=1)
    with (ROOT / "0.png").open("rb") as stream:
        (ROOT / "truncated.png").write_bytes(stream.read(2048))
    with (ROOT / "0.jpg").open("rb") as stream:
        (ROOT / "truncated.jpg").write_bytes(stream.read(4096))
    large = scene(8, (6000, 4000))
    large.save(ROOT / "large.jpg", quality=90)
    large.save(ROOT / "large.png", compress_level=1)
    print(ROOT)


if __name__ == "__main__":
    generate()
