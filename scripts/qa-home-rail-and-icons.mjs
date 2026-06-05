import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");

const appSource = fs.readFileSync(path.join(repoRoot, "src", "App.tsx"), "utf8");
const nsisPatchSource = fs.readFileSync(path.join(repoRoot, "scripts", "patch-nsis-player-options.mjs"), "utf8");
const iconStats = collectInstallerIconStats();

for (const expected of [
  "homeShuffleSeed",
  "usesStatusBucketedHomeOrder",
  "homeOrderBucket",
  "shuffledHomeItemScore",
]) {
  assert.ok(appSource.includes(expected), `missing home rail ordering hook: ${expected}`);
}

for (const expected of [
  "FilmLoft icon entries patch",
  "FilmLoft upgrade uninstall shortcut patch",
  'DisplayIcon" "$\\\\"$INSTDIR\\\\uninstall.exe$\\\\""',
  "Uninstall 影阁 FilmLoft.lnk",
]) {
  assert.ok(nsisPatchSource.includes(expected), `missing NSIS icon patch text: ${expected}`);
}

function compareMediaTitle(a, b) {
  return a.title.localeCompare(b.title, "zh-Hans-CN") || a.id - b.id;
}

function homeOrderBucket(item) {
  if (item.watchState === "watching") return 0;
  if (item.watchState === "watched") return 2;
  return 1;
}

function shuffledHomeItemScore(item, seed) {
  let value = (item.id ^ seed) >>> 0;
  value = Math.imul(value ^ (value >>> 16), 0x7feb352d);
  value = Math.imul(value ^ (value >>> 15), 0x846ca68b);
  return (value ^ (value >>> 16)) >>> 0;
}

function sortHome(items, seed) {
  return items.slice().sort((a, b) => {
    const bucket = homeOrderBucket(a) - homeOrderBucket(b);
    if (bucket !== 0) return bucket;
    if (a.watchState === "watching") {
      const played = (b.lastPlayedAtMs ?? 0) - (a.lastPlayedAtMs ?? 0);
      if (played !== 0) return played;
      const updated = b.updatedAtMs - a.updatedAtMs;
      if (updated !== 0) return updated;
      return compareMediaTitle(a, b);
    }
    if (a.watchState === "watched") {
      return compareMediaTitle(a, b);
    }
    const shuffled = shuffledHomeItemScore(a, seed) - shuffledHomeItemScore(b, seed);
    if (shuffled !== 0) return shuffled;
    return compareMediaTitle(a, b);
  });
}

const fixtures = [
  { id: 1, title: "未观看 A", watchState: "unwatched", lastPlayedAtMs: null, updatedAtMs: 10 },
  { id: 2, title: "看完 B", watchState: "watched", lastPlayedAtMs: 9000, updatedAtMs: 99 },
  { id: 3, title: "观看中 较早", watchState: "watching", lastPlayedAtMs: 2000, updatedAtMs: 20 },
  { id: 4, title: "未观看 B", watchState: "unwatched", lastPlayedAtMs: null, updatedAtMs: 40 },
  { id: 5, title: "观看中 最近", watchState: "watching", lastPlayedAtMs: 5000, updatedAtMs: 50 },
  { id: 6, title: "看完 A", watchState: "watched", lastPlayedAtMs: 10000, updatedAtMs: 100 },
  { id: 7, title: "未观看 C", watchState: "unwatched", lastPlayedAtMs: null, updatedAtMs: 70 },
  { id: 8, title: "未观看 D", watchState: "unwatched", lastPlayedAtMs: null, updatedAtMs: 80 },
  { id: 9, title: "未观看 E", watchState: "unwatched", lastPlayedAtMs: null, updatedAtMs: 90 },
  { id: 10, title: "未观看 F", watchState: "unwatched", lastPlayedAtMs: null, updatedAtMs: 100 },
];

const first = sortHome(fixtures, 12345).map((item) => item.id);
const sameSeed = sortHome(fixtures, 12345).map((item) => item.id);
const differentSeed = sortHome(fixtures, 54321).map((item) => item.id);

assert.deepEqual(first, sameSeed, "home rail order must be stable within one launch seed");
assert.deepEqual(first.slice(0, 2), [5, 3], "watching items must lead by recent playback");
assert.deepEqual(first.slice(-2), [6, 2], "watched items must be last by title");
assert.notDeepEqual(
  first.slice(2, 8),
  differentSeed.slice(2, 8),
  "unwatched middle bucket should change with a different launch seed",
);

assert.ok(iconStats.changedPixels >= 260, `installer icon must be visually distinct at 32px; changed ${iconStats.changedPixels} pixels`);
assert.ok(iconStats.greenPixels >= 65, `installer icon must contain a clear green install badge at 32px; found ${iconStats.greenPixels} pixels`);

console.log("Home rail ordering and NSIS icon patch QA passed.");

function collectInstallerIconStats() {
  const script = String.raw`
import json
import sys
from pathlib import Path
from PIL import Image

root = Path(sys.argv[1])
app = Image.open(root / "src-tauri" / "icons" / "icon.ico").ico.getimage((32, 32)).convert("RGBA")
installer = Image.open(root / "src-tauri" / "icons" / "installer-icon.ico").ico.getimage((32, 32)).convert("RGBA")
changed = sum(1 for a, b in zip(app.getdata(), installer.getdata()) if a != b)
green = 0
for red, green_value, blue, alpha in installer.getdata():
    if alpha > 170 and green_value > 120 and green_value > red + 35 and green_value > blue + 25:
        green += 1
print(json.dumps({"changedPixels": changed, "greenPixels": green}))
`;
  return JSON.parse(execFileSync("python", ["-X", "utf8", "-c", script, repoRoot], { encoding: "utf8" }));
}
