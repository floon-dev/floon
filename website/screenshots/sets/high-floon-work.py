#!/usr/bin/env python3
"""High Floon's stage: a copy of the plugin whose game shows a chosen scene
and holds still (high-floon-scene.ts), and two stand-ins for agents. They are
shells by the name of the agent, as floon knows agents by what runs."""
import os, shutil
from pathlib import Path

HERE = Path(__file__).resolve().parent; STAGE = Path(os.environ["SHOTS_STAGE"])
plugin = STAGE / "plugin"
shutil.rmtree(plugin, ignore_errors=True)
shutil.copytree(Path(os.environ["PLUGINS_AT"]) / "floon-plugin-high-floon", plugin, ignore=shutil.ignore_patterns(".git", "node_modules"))
shutil.copy(HERE / "high-floon-scene.ts", plugin / "game/stage.ts")
main = plugin / "game/main.ts"; source = main.read_text()
for old, new in (
    ('import { Game } from "./game";', 'import { Game } from "./game";\nimport { follow, mask } from "./stage";'),
    ("const game = new Game(progress, () => writeProgress(folder, progress));", "const game = new Game(progress, () => {});"),
    # The shape of a cell in these pictures, 16 by 36: kept, whatever the terminal says.
    ("let shape = 1;", "let shape = 36 / 2 / 16;"),
    ("  if (told && told !== shape) {", "  if (told === -1) {"),
    ("  game.tick(passed);\n", "  follow(game);\n"),
    ("  const drawn = canvas.draw();\n", "  const drawn = canvas.draw();\n  if (looks % 30 < 4) mask(canvas);\n"),
):
    assert source.count(old) == 1, old
    source = source.replace(old, new)
main.write_text(source)
for name in ("claude", "codex"):
    there = STAGE / "bin" / name
    there.unlink(missing_ok=True); shutil.copy("/bin/bash", there)
shutil.copy(HERE / "high-floon-agent.sh", STAGE / "bin/work.sh")
