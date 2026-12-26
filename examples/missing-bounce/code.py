from PIL import Image, ImageDraw, ImageFont
from pathlib import Path
import re
font = ImageFont.truetype('/System/Library/Fonts/Menlo.ttc',54)
lines = Path("animation.cjs").read_text().strip().splitlines()[2:-2]
image = Image.new('RGBA',(1920,1000))
canvas = ImageDraw.Draw(image)
for i,line in enumerate(lines):
    x=65
    for part in re.findall(r'[\w.]+|\W',line):
        color=("#ffdc75" if part in ("durationInFrames","measureSpring") else "#9ae3ab" if part[0].isdigit() else "#ffa5a6" if part=="const" else "#64dbef" if part in ("position","spring") else "#edf5fa")
        canvas.text((x,58+102*i),part,font=font,anchor='la',fill=color)
        x+=font.getlength(part)
    assert x<1890
image.save("media/code.png")
