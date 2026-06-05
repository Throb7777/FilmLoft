from __future__ import annotations

from collections import deque
from pathlib import Path

from PIL import Image, ImageDraw, ImageFilter, ImageFont


ROOT = Path(__file__).resolve().parents[1]
SOURCE = ROOT / "app.png"
TAURI_ICONS = ROOT / "src-tauri" / "icons"
PUBLIC = ROOT / "public"


def is_background(pixel: tuple[int, int, int]) -> bool:
    r, g, b = pixel
    return r >= 232 and g >= 232 and b >= 232 and max(pixel) - min(pixel) <= 18


def edge_connected_background(image: Image.Image) -> Image.Image:
    rgb = image.convert("RGB")
    width, height = rgb.size
    pixels = rgb.load()
    mask = Image.new("L", (width, height), 0)
    mask_pixels = mask.load()
    queue: deque[tuple[int, int]] = deque()

    def push(x: int, y: int) -> None:
        if mask_pixels[x, y] == 0 and is_background(pixels[x, y]):
            mask_pixels[x, y] = 255
            queue.append((x, y))

    for x in range(width):
        push(x, 0)
        push(x, height - 1)
    for y in range(height):
        push(0, y)
        push(width - 1, y)

    while queue:
        x, y = queue.popleft()
        if x > 0:
            push(x - 1, y)
        if x + 1 < width:
            push(x + 1, y)
        if y > 0:
            push(x, y - 1)
        if y + 1 < height:
            push(x, y + 1)

    return mask


def neutral_light_background(image: Image.Image) -> Image.Image:
    rgb = image.convert("RGB")
    width, height = rgb.size
    pixels = rgb.load()
    mask = Image.new("L", (width, height), 0)
    mask_pixels = mask.load()
    for y in range(height):
        for x in range(width):
            if is_background(pixels[x, y]):
                mask_pixels[x, y] = 255
    return mask


def transparent_master() -> Image.Image:
    source = Image.open(SOURCE).convert("RGB")
    background = Image.composite(
        Image.new("L", source.size, 255),
        edge_connected_background(source),
        neutral_light_background(source),
    )
    alpha = Image.eval(background.filter(ImageFilter.GaussianBlur(1.2)), lambda value: 255 - value)
    rgba = source.convert("RGBA")
    rgba.putalpha(alpha)
    bbox = alpha.getbbox()
    if bbox:
        left, top, right, bottom = bbox
        pad = 24
        left = max(0, left - pad)
        top = max(0, top - pad)
        right = min(rgba.width, right + pad)
        bottom = min(rgba.height, bottom + pad)
        rgba = rgba.crop((left, top, right, bottom))

    canvas_size = 1024
    canvas = Image.new("RGBA", (canvas_size, canvas_size), (0, 0, 0, 0))
    scale = min(900 / rgba.width, 900 / rgba.height)
    resized = rgba.resize((round(rgba.width * scale), round(rgba.height * scale)), Image.Resampling.LANCZOS)
    canvas.alpha_composite(resized, ((canvas_size - resized.width) // 2, (canvas_size - resized.height) // 2))
    return canvas


def save_icons(master: Image.Image) -> None:
    TAURI_ICONS.mkdir(parents=True, exist_ok=True)
    PUBLIC.mkdir(parents=True, exist_ok=True)

    save_replacing(master, TAURI_ICONS / "app.png")
    save_replacing(master.resize((512, 512), Image.Resampling.LANCZOS), TAURI_ICONS / "icon.png")
    save_replacing(master.resize((192, 192), Image.Resampling.LANCZOS), PUBLIC / "app-icon.png")
    save_replacing(master.resize((64, 64), Image.Resampling.LANCZOS), PUBLIC / "favicon.png")

    ico_sizes = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    save_replacing(master, TAURI_ICONS / "icon.ico", sizes=ico_sizes)
    save_replacing(badged_icon(master, "install"), TAURI_ICONS / "installer-icon.ico", sizes=ico_sizes)
    save_replacing(badged_icon(master, "uninstall"), TAURI_ICONS / "uninstaller-icon.ico", sizes=ico_sizes)


def badged_icon(master: Image.Image, mode: str) -> Image.Image:
    image = master.copy().convert("RGBA")
    overlay = Image.new("RGBA", image.size, (0, 0, 0, 0))
    draw = ImageDraw.Draw(overlay)
    if mode == "install":
        cx, cy, radius = 766, 744, 248
    else:
        cx, cy, radius = 748, 748, 210
    draw.ellipse((cx - radius + 18, cy - radius + 28, cx + radius + 18, cy + radius + 28), fill=(0, 0, 0, 120))
    if mode == "uninstall":
        fill = (195, 55, 68, 246)
        outline = (255, 199, 205, 210)
    else:
        fill = (37, 155, 90, 252)
        outline = (217, 255, 229, 230)
    outline_width = 24 if mode == "install" else 18
    draw.ellipse((cx - radius, cy - radius, cx + radius, cy + radius), fill=fill, outline=outline, width=outline_width)
    draw.ellipse((cx - radius + 32, cy - radius + 32, cx + radius - 32, cy + radius - 32), outline=(255, 255, 255, 70), width=10)
    if mode == "uninstall":
        draw.line((cx - 84, cy - 84, cx + 84, cy + 84), fill=(255, 255, 255, 245), width=54)
        draw.line((cx + 84, cy - 84, cx - 84, cy + 84), fill=(255, 255, 255, 245), width=54)
    else:
        draw.line((cx, cy - 132, cx, cy + 36), fill=(255, 255, 255, 250), width=68)
        draw.polygon([(cx - 126, cy - 6), (cx + 126, cy - 6), (cx, cy + 138)], fill=(255, 255, 255, 250))
        draw.line((cx - 130, cy + 156, cx + 130, cy + 156), fill=(255, 255, 255, 235), width=48)
    image.alpha_composite(overlay)
    return image


def save_replacing(image: Image.Image, path: Path, **kwargs: object) -> None:
    temp_path = path.with_name(f"{path.stem}.tmp{path.suffix}")
    image.save(temp_path, **kwargs)
    temp_path.replace(path)


def load_font(size: int, bold: bool = False) -> ImageFont.FreeTypeFont | ImageFont.ImageFont:
    names = ["msyhbd.ttc", "simhei.ttf", "segoeuib.ttf", "seguisb.ttf"] if bold else ["msyh.ttc", "segoeui.ttf", "arial.ttf"]
    for name in names:
        path = Path("C:/Windows/Fonts") / name
        if path.exists():
            return ImageFont.truetype(str(path), size)
    return ImageFont.load_default()


def paste_icon(canvas: Image.Image, icon: Image.Image, box: tuple[int, int, int, int]) -> None:
    left, top, width, height = box
    resized = icon.resize((width, height), Image.Resampling.LANCZOS)
    canvas.alpha_composite(resized, (left, top))


def vertical_gradient(width: int, height: int, top_color: tuple[int, int, int], bottom_color: tuple[int, int, int]) -> Image.Image:
    image = Image.new("RGBA", (width, height))
    pixels = image.load()
    for y in range(height):
        t = y / max(height - 1, 1)
        color = tuple(round(top_color[i] * (1 - t) + bottom_color[i] * t) for i in range(3))
        for x in range(width):
            pixels[x, y] = (*color, 255)
    return image


def save_installer_artwork(master: Image.Image) -> None:
    header = vertical_gradient(150, 57, (13, 26, 42), (5, 10, 18))
    draw = ImageDraw.Draw(header)
    draw.rounded_rectangle((4, 6, 52, 51), radius=10, fill=(18, 38, 61, 210), outline=(85, 148, 204, 160))
    paste_icon(header, master, (9, 7, 38, 38))
    draw.text((58, 12), "影阁", font=load_font(14, bold=True), fill=(240, 247, 255))
    draw.text((59, 31), "FilmLoft", font=load_font(11, bold=True), fill=(185, 211, 238))
    save_replacing(header.convert("RGB"), TAURI_ICONS / "installer-header.bmp")

    sidebar = vertical_gradient(164, 314, (11, 25, 41), (2, 7, 14))
    draw = ImageDraw.Draw(sidebar)
    draw.rounded_rectangle((22, 36, 142, 156), radius=24, fill=(16, 36, 58, 220), outline=(82, 144, 198, 135))
    paste_icon(sidebar, master, (34, 44, 96, 96))
    draw.text((34, 184), "影阁", font=load_font(22, bold=True), fill=(244, 249, 255))
    draw.text((34, 211), "FilmLoft", font=load_font(15, bold=True), fill=(188, 215, 241))
    draw.line((36, 232, 128, 232), fill=(81, 144, 199), width=2)
    draw.text((38, 248), "Your local", font=load_font(11), fill=(152, 176, 204))
    draw.text((38, 265), "film library", font=load_font(11), fill=(152, 176, 204))
    save_replacing(sidebar.convert("RGB"), TAURI_ICONS / "installer-sidebar.bmp")


def main() -> None:
    master = transparent_master()
    save_icons(master)
    save_installer_artwork(master)
    corner = master.getpixel((0, 0))
    if master.mode != "RGBA" or corner[3] != 0:
        raise RuntimeError("generated icon is not transparent at the corner")
    print(f"generated {TAURI_ICONS / 'app.png'}, app/installer/uninstaller ico files and NSIS artwork")


if __name__ == "__main__":
    main()
