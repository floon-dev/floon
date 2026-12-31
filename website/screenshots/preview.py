#!/usr/bin/env python3
"""The website on this computer, with the plugins' pictures as they lie in
the plugins' folders beside this repository: how the pages will look once
the plugins are released.

    PORT=8137 ./preview.py

The list says which plugins there are; it is read from floon-plugin-list
beside this repository, or from the folder PLUGINS names.
"""
import os
import shutil
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
WEBSITE, BESIDE = HERE.parent, HERE.parents[2]
FOLDERS = Path(os.environ.get("PLUGINS_AT", BESIDE / "floon-plugins"))
os.environ.setdefault("PLUGINS", str(BESIDE / "floon-plugin-list"))
os.environ.setdefault("PORT", "8137")
sys.path.insert(0, str(WEBSITE))
import plugins  # noqa: E402

usual = plugins.fetched


def from_folder(entry, files_of):
    folder = FOLDERS / Path(entry["repository"]).name
    if not folder.is_dir():
        return usual(entry, files_of)
    place = plugins.CACHE / f"preview-{entry['id']}"
    shutil.rmtree(place, ignore_errors=True)
    place.mkdir(parents=True)
    # The list still names the pictures of the version released last.
    manifest = tomllib.loads((folder / "plugin.toml").read_text())
    entry = {**entry, "about": {**entry["about"], "images": manifest.get("images", [])}}
    plugins.collect(plugins.Folder(folder), entry, place)
    return place


plugins.fetched = from_folder
import build  # noqa: E402
import dev  # noqa: E402

build.build()
if "--build" not in sys.argv:
    server = dev.ThreadingHTTPServer(("127.0.0.1", dev.PORT), dev.partial(dev.Handler, directory=str(WEBSITE)))
    server.daemon_threads = True
    print(f"Website on http://127.0.0.1:{dev.PORT}/ (Ctrl+C stops)", file=sys.stderr)
    server.serve_forever()
