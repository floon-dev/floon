"""Packs a cloud again with its transparency compressed too: slim.py file.webp"""
import os
import sys

from PIL import Image

path = sys.argv[1]
picture = Image.open(path).convert("RGBA")
picture.save(path, "WEBP", quality=72, alpha_quality=70, method=6)
print(f"{os.path.getsize(path) // 1024} KB")
