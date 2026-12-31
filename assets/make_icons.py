"""Turn icon.svg into the icons the app and the installer use. Needs: pip install resvg_py pillow"""
import io
from pathlib import Path
import resvg_py
from PIL import Image

here = Path(__file__).resolve().parent

def render(n):
    png = bytes(resvg_py.svg_to_bytes(svg_path=str(here / "icon.svg"), width=n, height=n))
    return Image.open(io.BytesIO(png)).convert("RGBA")

for n in (32, 128):
    render(n).save(here / f"icon-{n}.png")
sizes = (16, 20, 24, 32, 40, 48, 64, 128, 256)
images = [render(n) for n in sizes]
images[-1].save(here / "icon.ico", bitmap_format="bmp", sizes=[(n, n) for n in sizes], append_images=images[:-1])
