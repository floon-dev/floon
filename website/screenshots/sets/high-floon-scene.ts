// On the stage only: the game shows a chosen scene and holds still, so that a
// picture can be taken of it. Copied beside game/main.ts by high-floon-work.py.
//
// scene.json in the home folder says which:
//   {"mode": "fly", "level": 4, "seed": 6, "at": 7.9, "boss": true}
//   {"mode": "map", "level": 8, "marked": 5}    {"mode": "title", "level": 5, "seed": 4}

import { readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";

import { Canvas } from "./canvas";
import { Flight } from "./flight";
import { Game } from "./game";
import { Autopilot, PILOTS } from "./pilots";
import { nothingYet, type Medal, type Progress } from "./record";
import { Scene } from "./scene";
import { STEP } from "./time";

export interface Shown {
  mode: "fly" | "map" | "title";
  /** How many levels are done; also the one that is flown. */
  level: number;
  marked?: number;
  seed?: number;
  /** After so many seconds. */
  at?: number;
  boss?: boolean;
  /** What the bosses before left. */
  upgrades?: Progress["upgrades"];
}

const HOME = process.env.HOME ?? ".";
const MEDALS: Medal[] = [1, 2, 3, 1, 2, 3, 1, 2, 2, 1, 1];
const BEST = [8_120, 11_460, 14_900, 9_730, 17_250, 20_500, 12_080, 18_640, 19_900, 16_300, 15_020];

/** What somebody reached who has done so many levels: invented. */
function reachedBy({ level, marked, upgrades = {} }: Shown): Progress {
  const levels = Object.fromEntries(MEDALS.slice(0, level).map((medal, n) => [n, { medal, best: BEST[n]! }]));
  return { ...nothingYet(), best: 48_210, far: 9_400, stars: 640, taught: 30, level: marked ?? level, levels, upgrades, picture: "fine" };
}

/** Brings the game to a scene; it is not ticked after it. */
export function stage(game: Game, shown: Shown): void {
  // What is private in the game is the stage's business.
  const it = game as any;
  let seed = shown.seed ?? 1;
  it.seed = () => seed;
  Object.assign(game.progress, reachedBy(shown));
  it.isSeen = true;
  it.lastKey = it.clock;
  if (shown.mode !== "fly") {
    it.show(shown.mode);
    for (let time = 0; time < (shown.at ?? 2); time += STEP) game.tick(STEP);
    return;
  }
  const { progress } = game;
  if (shown.boss) progress.bosses = [shown.level];
  const flight = new Flight(seed, { level: shown.level, upgrades: progress.upgrades, atBoss: !!shown.boss });
  const pilot = new Autopilot(seed, PILOTS.perfect!);
  game.flight = flight;
  it.flown = it.balloon;
  it.scene = new Scene();
  it.turn("fly");
  const { random } = Math;
  // Also what is thrown about falls the same way each time.
  let state = seed + 1;
  Math.random = () => (state = (state * 16_807) % 2_147_483_647) / 2_147_483_647;
  for (let time = 0; time < (shown.at ?? 10); time += STEP) {
    it.clock += STEP;
    it.run(STEP, () => {
      flight.step(pilot.controls(flight));
      if (flight.offers) flight.take(0);
    });
  }
  Math.random = random;
}

let changed = 0;
/** Shows what scene.json says, once it says something else. */
export function follow(game: Game): void {
  const at = statSync(join(HOME, "scene.json"), { throwIfNoEntry: false })?.mtimeMs ?? 0;
  if (at === changed) return;
  changed = at;
  stage(game, JSON.parse(readFileSync(join(HOME, "scene.json"), "utf8")) as Shown);
}

/** Says which cells have text: high-floon-clean.py leaves them alone. */
export function mask(canvas: Canvas): void {
  const { signs } = canvas as any;
  writeFileSync(join(HOME, "mask.json"), JSON.stringify({ columns: canvas.columns, rows: canvas.rows, text: signs.map((sign: string) => (sign ? 1 : 0)) }));
}
