// Pixel comparison only. Reference images are never created or replaced.
import { spawnSync } from "node:child_process";
import { lstatSync, readFileSync, realpathSync } from "node:fs";
import { join } from "node:path";

const [reference, candidate, percent = "0.2"] = process.argv.slice(2);
const maxPercent = Number(percent);
const channelTolerance = 12;
const screens = ["diary", "nutrients", "trends", "profile", "settings"];

function fail(message) {
  console.log(JSON.stringify({ pass: false, error: message }));
  process.exit(2);
}

if (!reference || !candidate || process.argv.length > 5 || !percent.trim() ||
    !Number.isFinite(maxPercent) || maxPercent < 0 || maxPercent >= 100) {
  fail("Usage: node compare.mjs REFERENCE_DIR CANDIDATE_DIR [maxChangedPercent]");
}
try {
  if (realpathSync(reference) === realpathSync(candidate)) fail("Choose two different directories");
} catch { fail("Missing or unreadable screenshot directory"); }

function read(directory, name) {
  const path = join(directory, name);
  if (!lstatSync(path, { throwIfNoEntry: false })?.isFile()) return null;
  const bytes = readFileSync(path);
  if (bytes.length < 24 || bytes.toString("hex", 0, 8) !== "89504e470d0a1a0a") throw Error("Invalid PNG");
  const width = bytes.readUInt32BE(16), height = bytes.readUInt32BE(20);
  const length = width * height * 4;
  if (!length || length > 134217728) throw Error("Invalid or excessive dimensions");
  // Read a single local PNG via stdin. Ignore text chunks and encoded file size.
  const result = spawnSync("ffmpeg", [
    "-v", "error", "-xerror", "-threads", "1", "-f", "image2pipe", "-c:v", "png",
    "-i", "pipe:0", "-frames:v", "1", "-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1",
  ], { input: bytes, maxBuffer: length + 1024, timeout: 15000 });
  if (result.error?.code === "ENOENT") fail("FFmpeg is required");
  if (result.status !== 0 || result.stdout.length !== length) throw Error("PNG decoding failed");
  return { width, height, pixels: result.stdout };
}

function compare(name) {
  const a = read(reference, name), b = read(candidate, name);
  if (!a || !b) return { name, pass: false, missingReference: !a, missingCandidate: !b };
  const { width, height } = a;
  if (width !== b.width || height !== b.height) {
    return { name, pass: false, referenceSize: [width, height], candidateSize: [b.width, b.height] };
  }
  let changed = 0, left = width, top = height, right = -1, bottom = -1;
  for (let i = 0; i < a.pixels.length; i += 4) {
    for (let j = i; j < i + 4; j++) {
      if (Math.abs(a.pixels[j] - b.pixels[j]) <= channelTolerance) continue;
      const x = i / 4 % width, y = Math.floor(i / 4 / width);
      left = Math.min(left, x); top = Math.min(top, y);
      right = Math.max(right, x); bottom = Math.max(bottom, y);
      changed++;
      break;
    }
  }
  const changedPercent = changed * 100 / (width * height);
  return { name, width, height, pass: changedPercent <= maxPercent, changed, changedPercent,
    bounds: changed ? { left, top, right, bottom } : null };
}

const results = screens.map(screen => {
  const name = screen + ".png";
  try { return compare(name); }
  catch (error) { return { name, pass: false, error: error.message }; }
});
const pass = results.every(screen => screen.pass);
console.log(JSON.stringify({ pass, maxPercent, channelTolerance, results }, null, 2));
process.exitCode = pass ? 0 : 1;
