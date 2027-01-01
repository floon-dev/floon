#!/usr/bin/env python3
"""Draws a plugin's og-image.png, the picture that links to its page show,
from its plugin.toml, icon and a picture:

    ./plugin-og.py ~/floon-plugin-logbook --part 548,72 --width 1440
    ./plugin-og.py ~/floon-plugin-github-actions --picture images/panel.png --width 548

    --picture   which of its pictures, else the first
    --part      from where in the picture on, in its pixels: what matters
    --width     how wide the whole picture is drawn, in pixels of 1200
    --card      a small picture that lies on the first, such as an agent's answer

Needs google-chrome and Pillow. Not deployed."""

import argparse
import html
import subprocess
import tempfile
import tomllib
from pathlib import Path

from PIL import Image

WEBSITE = Path(__file__).resolve().parent.parent
SIZE = (1200, 630)
# The sky of its first category, as its page has it: light above, warm below.
SKIES = {
    "git": ("#BFDDF3", "#DCEBF6", "#FBEDE2"),
    "agents": ("#FFE3BC", "#FFEBD2", "#FFF3E6"),
    "services": ("#DCD6F5", "#EEDDEB", "#FFE4D6"),
}
SKY = ("#D3E5F1", "#F3EEEA", "#FFDCC9")

PAGE = """<!doctype html>
<html lang="en"><head><meta charset="utf-8"><style>
  @font-face {{ font-family: 'Fredoka'; font-weight: 300 700; src: url({website}/fonts/fredoka.woff2) format('woff2'); }}
  @font-face {{ font-family: 'Flex Round'; font-weight: 400 700; src: url({website}/fonts/flex-round.woff2) format('woff2'); }}
  @font-face {{ font-family: 'Flex'; font-weight: 400 600; src: url({website}/fonts/flex.woff2) format('woff2'); }}
  * {{ box-sizing: border-box; margin: 0; }}
  body {{ position: relative; width: 1200px; height: 630px; overflow: hidden; color: #16181D; font-family: 'Flex', sans-serif;
    background: linear-gradient(180deg, {high} 0%, {middle} 55%, {low} 100%); }}
  .cloud {{ position: absolute; }}
  .thread {{ position: absolute; top: 0; left: 136px; width: 2.5px; height: 62px; background: #93493A; }}
  .tile {{ position: absolute; top: 60px; left: 70px; display: grid; place-items: center; width: 134px; height: 134px; border-radius: 38px;
    background: linear-gradient(#fff, #FBF6F2); box-shadow: inset 0 1px 0 #fff, 0 0 0 1px rgb(120 60 30 / 0.06), 0 26px 40px -14px rgb(92 34 16 / 0.36); }}
  .tile img {{ width: 84px; height: 84px; }}
  .text {{ position: absolute; top: 232px; left: 70px; width: 520px; }}
  h1 {{ font: 560 {name_size}px/0.98 'Flex Round', sans-serif; letter-spacing: -0.042em; text-wrap: balance; }}
  .for {{ margin-top: 10px; color: #E4502F; font: 560 40px/1.1 'Flex Round', sans-serif; letter-spacing: -0.03em; }}
  p {{ margin-top: 22px; color: #3F444E; font-size: 28px; line-height: 1.36; text-wrap: balance; }}
  .window {{ position: absolute; top: 84px; left: 640px; width: 640px; height: 640px; overflow: hidden; border-radius: 22px; background: #15181D;
    box-shadow: 0 0 0 1px #0C0D13, inset 0 1px 0 rgb(255 255 255 / 0.2), 0 34px 70px -20px rgb(92 34 16 / 0.6); }}
  .window img {{ position: absolute; display: block; height: auto; }}
  .card {{ position: absolute; right: 26px; bottom: 28px; width: 620px; padding: 2px 16px; border-radius: 16px; background: #111217;
    box-shadow: 0 0 0 1px rgb(255 255 255 / 0.16), 0 24px 50px -12px rgb(0 0 0 / 0.75); }}
</style></head><body>
  <img class="cloud" style="width: 420px; top: -4px; left: 300px; opacity: 0.85" src="{website}/img/cloud-2.webp" alt="">
  <img class="cloud" style="width: 1500px; top: 400px; left: -420px" src="{website}/img/cloud-bank.webp" alt="">
  <span class="thread"></span><span class="tile"><img src="{icon}" alt=""></span>
  <div class="text"><h1>{name}</h1><div class="for">Plugin for floon</div><p>{description}</p></div>
  <div class="window"><img src="{picture}" style="width: {width}px; left: -{left}px; top: -{top}px" alt=""></div>
  {card}
</body></html>
"""


def main():
    read = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    read.add_argument("folder", type=Path)
    read.add_argument("--picture")
    read.add_argument("--part", default="0,0")
    read.add_argument("--width", type=int, default=1280)
    read.add_argument("--card", type=Path)
    given = read.parse_args()
    folder = given.folder.resolve()
    about = tomllib.loads((folder / "plugin.toml").read_text())
    picture = folder / (given.picture or about["images"][0])
    with Image.open(picture) as image:
        scale = given.width / image.width
    left, top = (round(int(at) * scale) for at in given.part.split(","))
    high, middle, low = SKIES.get(next(iter(about.get("categories", [])), ""), SKY)
    longest = max(map(len, about["name"].split()))
    page = PAGE.format(
        website=WEBSITE.as_uri(), icon=(folder / about["icon"]).as_uri(), picture=picture.as_uri(),
        name=html.escape(about["name"]), description=html.escape(about["description"].rstrip(".")),
        name_size=84 if len(about["name"]) <= 16 and longest <= 10 else 62,
        card=f'<img class="card" src="{given.card.resolve().as_uri()}" alt="">' if given.card else "",
        width=given.width, left=left, top=top, high=high, middle=middle, low=low,
    )
    with tempfile.TemporaryDirectory() as work:
        work = Path(work)
        (work / "page.html").write_text(page)
        subprocess.run(
            ["google-chrome", "--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run",
             f"--user-data-dir={work}/profile", "--window-size=1200,630", "--force-device-scale-factor=2",
             "--virtual-time-budget=4000", f"--screenshot={work}/drawn.png", (work / "page.html").as_uri()],
            check=True, capture_output=True, timeout=60,
        )
        drawn = Image.open(work / "drawn.png").convert("RGB").resize(SIZE, Image.LANCZOS)
    drawn.save(folder / "og-image.png", optimize=True)
    print(f"{folder.name}/og-image.png written")


if __name__ == "__main__":
    main()
