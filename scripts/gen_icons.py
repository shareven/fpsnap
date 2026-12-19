"""FPSnap 图标生成器：仪表盘风格（深色渐变底 + 绿色弧线 + 指针）

用法: python3 gen_icons2.py <输出目录>
额外产物: tray-template.png（macOS 菜单栏单色模板图标）
"""
import math
import os
import shutil
import sys

from PIL import Image, ImageDraw, ImageFilter

OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)

SS = 4  # 超采样倍数
GREEN_DARK = (22, 163, 74)
GREEN = (74, 222, 128)
GREEN_LIGHT = (134, 239, 172)
DIM = (51, 65, 85)
DIM_LIGHT = (71, 85, 105)
START, SWEEP = 135.0, 270.0  # 弧线起止（度，y 轴向下）
VALUE = 0.75  # 指针位置（占弧线比例）


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t + 0.5) for i in range(len(a)))


def squircle_mask(W, inset):
    """超椭圆 (n=5) 近似 macOS 图标圆角矩形"""
    n = 5.0
    e = 2.0 / n
    a = W * (1 - 2 * inset) / 2
    c = W / 2
    pts = []
    for i in range(1800):
        t = 2 * math.pi * i / 1800
        cs, sn = math.cos(t), math.sin(t)
        pts.append((c + a * math.copysign(abs(cs) ** e, cs), c + a * math.copysign(abs(sn) ** e, sn)))
    mask = Image.new("L", (W, W), 0)
    ImageDraw.Draw(mask).polygon(pts, fill=255)
    return mask


def gradient_layers(W):
    """低分辨率生成渐变再放大（纯像素循环只在 256² 上进行）"""
    G = 256
    c1, c2 = (17, 27, 45), (9, 24, 21)
    base = Image.new("RGB", (G, G))
    glow = Image.new("L", (G, G))
    hi = Image.new("L", (G, G))
    bp, gp, hp = base.load(), glow.load(), hi.load()
    gcx, gcy, gr = 0.5, 1.05, 0.78
    for y in range(G):
        for x in range(G):
            t = (x + y) / (2 * G - 2)
            bp[x, y] = lerp(c1, c2, t)
            dx, dy = x / G - gcx, y / G - gcy
            d = math.hypot(dx, dy) / gr
            gp[x, y] = int(140 * max(0.0, 1 - d) ** 2)
            hp[x, y] = int(26 * max(0.0, 1 - y / (0.6 * G)))
    return (base.resize((W, W), Image.BICUBIC),
            glow.resize((W, W), Image.BICUBIC),
            hi.resize((W, W), Image.BICUBIC))


def draw_arc(layer, W, color_fn, lw, r, cx, cy, steps=720, f0=0.0, f1=1.0):
    """从弧线比例 f0 画到 f1；color_fn(f) 接收全局比例 f。
    用密集的圆点叠加成粗弧线（PIL 对极短线段的栅格化不稳定，会产生径向条纹）"""
    d = ImageDraw.Draw(layer)
    rr = lw / 2
    for i in range(steps + 1):
        f = f0 + (f1 - f0) * i / steps
        a = math.radians(START + SWEEP * f)
        x, y = cx + r * math.cos(a), cy + r * math.sin(a)
        d.ellipse([x - rr, y - rr, x + rr, y + rr], fill=color_fn(f))


def make(size, inset=0.0):
    W = size * SS
    cx, cy = W / 2, W * 0.53
    r = W * 0.315
    lw = W * 0.07

    base, glow, hi = gradient_layers(W)
    bg = base.convert("RGBA")
    bg.paste(Image.new("RGB", (W, W), (16, 185, 129)), (0, 0), glow)
    bg.paste(Image.new("RGB", (W, W), (255, 255, 255)), (0, 0), hi)

    # 表盘
    dial = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    dd = ImageDraw.Draw(dial)
    dd.ellipse([cx - r, cy - r, cx + r, cy + r], fill=(255, 255, 255, 14))
    bg.alpha_composite(dial)

    # 亮色部分（带发光）
    val = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    draw_arc(val, W, lambda f: lerp(GREEN_DARK, GREEN_LIGHT, (f / VALUE) ** 1.2) + (255,), lw, r, cx, cy, f1=VALUE)
    alpha = val.split()[3].filter(ImageFilter.GaussianBlur(W * 0.03)).point(lambda v: v * 3 // 5)
    glow_layer = Image.new("RGBA", (W, W), (74, 222, 128, 0))
    glow_layer.putalpha(alpha)
    bg.alpha_composite(glow_layer)
    bg.alpha_composite(val)

    # 余下部分（暗色）
    rest = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    draw_arc(rest, W, lambda f: lerp(DIM, DIM_LIGHT, (f - VALUE) / (1 - VALUE)) + (255,), lw, r, cx, cy, f0=VALUE)
    bg.alpha_composite(rest)

    # 刻度
    ticks = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    td = ImageDraw.Draw(ticks)
    for k in range(9):
        a = math.radians(START + SWEEP * k / 8)
        r1, r2 = r - lw * 0.5 - W * 0.03, r - lw * 0.5 - W * 0.085
        td.line([(cx + r1 * math.cos(a), cy + r1 * math.sin(a)), (cx + r2 * math.cos(a), cy + r2 * math.sin(a))],
                fill=(255, 255, 255, 70), width=int(W * 0.014))
    bg.alpha_composite(ticks)

    # 指针
    a = math.radians(START + SWEEP * VALUE)
    dx, dy = math.cos(a), math.sin(a)
    px, py = -dy, dx
    L = r - lw * 0.5 - W * 0.1
    hw, tail = W * 0.024, W * 0.07
    poly = [(cx + dx * L, cy + dy * L),
            (cx + px * hw - dx * tail * 0.3, cy + py * hw - dy * tail * 0.3),
            (cx - dx * tail, cy - dy * tail),
            (cx - px * hw - dx * tail * 0.3, cy - py * hw - dy * tail * 0.3)]
    needle = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    ImageDraw.Draw(needle).polygon(poly, fill=(241, 245, 249, 255))
    sh = Image.new("L", (W, W), 0)
    ImageDraw.Draw(sh).polygon(poly, fill=110)
    sh = sh.filter(ImageFilter.GaussianBlur(W * 0.012))
    bg.paste(Image.new("RGB", (W, W), (0, 0, 0)), (int(W * 0.006), int(W * 0.016)), sh)
    bg.alpha_composite(needle)

    # 中心轴
    hub = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    hd = ImageDraw.Draw(hub)
    hr = W * 0.05
    hd.ellipse([cx - hr, cy - hr, cx + hr, cy + hr], fill=(13, 21, 38, 255), outline=GREEN + (255,), width=int(W * 0.016))
    bg.alpha_composite(hub)

    bg.putalpha(squircle_mask(W, inset))
    return bg.resize((size, size), Image.LANCZOS)


def make_tray(size=44):
    """macOS 菜单栏模板图标：黑色 + alpha，系统自动适配明暗模式"""
    W = size * 8
    cx, cy = W / 2, W * 0.5
    r, lw = W * 0.34, W * 0.11
    img = Image.new("RGBA", (W, W), (0, 0, 0, 0))
    draw_arc(img, W, lambda f: (0, 0, 0, 255), lw, r, cx, cy, steps=360)
    a = math.radians(START + SWEEP * VALUE)
    dx, dy = math.cos(a), math.sin(a)
    px, py = -dy, dx
    L, hw, tail = r - lw * 0.5 - W * 0.06, W * 0.05, W * 0.1
    poly = [(cx + dx * L, cy + dy * L),
            (cx + px * hw, cy + py * hw),
            (cx - dx * tail, cy - dy * tail),
            (cx - px * hw, cy - py * hw)]
    ImageDraw.Draw(img).polygon(poly, fill=(0, 0, 0, 255))
    return img.resize((size, size), Image.LANCZOS)


for n in (1024, 512, 256, 128, 32):
    make(n).save(os.path.join(OUT, f"{n}x{n}.png"))
make(256).save(os.path.join(OUT, "128x128@2x.png"))
make(512).save(os.path.join(OUT, "icon.png"))
make_tray(44).save(os.path.join(OUT, "tray-template.png"))

# .icns（macOS 图标按 HIG 四周留白 10%）
iconset = os.path.join(OUT, "icon.iconset")
os.makedirs(iconset, exist_ok=True)
for n in (16, 32, 128, 256, 512):
    make(n, 0.1).save(os.path.join(iconset, f"icon_{n}x{n}.png"))
    make(n * 2, 0.1).save(os.path.join(iconset, f"icon_{n}x{n}@2x.png"))
os.system(f'iconutil -c icns "{iconset}" -o "{os.path.join(OUT, "icon.icns")}"')
shutil.rmtree(iconset)
make(256).save(os.path.join(OUT, "icon.ico"), sizes=[(16, 16), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
print("icons ok:", sorted(os.listdir(OUT)))
