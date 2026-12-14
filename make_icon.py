"""生成 DiskSweep 图标：深蓝圆角底 + 白色磁盘环 + 右下清扫笔触。"""
from PIL import Image, ImageDraw
import os

S = 1024


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(3))


def make():
    img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    # 圆角矩形底：竖向渐变
    grad = Image.new("RGBA", (S, S))
    gd = ImageDraw.Draw(grad)
    top, bot = (59, 130, 246), (29, 78, 216)
    for y in range(S):
        gd.line([(0, y), (S, y)], fill=lerp(top, bot, y / (S - 1)) + (255,))
    mask = Image.new("L", (S, S), 0)
    ImageDraw.Draw(mask).rounded_rectangle([0, 0, S - 1, S - 1], radius=228, fill=255)
    img.paste(grad, (0, 0), mask)

    d = ImageDraw.Draw(img)
    cx, cy, r, w = 470, 470, 250, 74
    # 磁盘环：3/4 弧，右上留缺口
    d.arc([cx - r, cy - r, cx + r, cy + r], start=-38, end=245, fill=(255, 255, 255, 255), width=w)
    # 环内圆心点
    d.ellipse([cx - 52, cy - 52, cx + 52, cy + 52], fill=(255, 255, 255, 255))
    # 缺口处飞出的小方块（被清扫出去的空间）
    d.rounded_rectangle([648, 214, 742, 308], radius=28, fill=(147, 197, 253, 255))
    d.rounded_rectangle([764, 342, 838, 416], radius=24, fill=(191, 219, 254, 205))
    return img


def main():
    out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "resources")
    os.makedirs(out, exist_ok=True)
    big = make()
    big.save(os.path.join(out, "disksweep-icon.png"))
    big.resize((256, 256), Image.LANCZOS).save(
        os.path.join(out, "disksweep.ico"),
        sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)],
    )
    print("icon written", os.path.getsize(os.path.join(out, "disksweep.ico")), "bytes")


if __name__ == "__main__":
    main()
