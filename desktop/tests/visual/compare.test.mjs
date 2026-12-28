import { strict as assert } from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

function png(size, box) {
  return execFileSync("ffmpeg", [
    "-v", "error", "-f", "lavfi", "-i", "color=black:s=" + size,
    ...(box ? ["-vf", "drawbox=10:20:" + box + ":white:fill"] : []),
    "-frames:v", "1", "-threads", "1", "-c:v", "png", "-f", "image2pipe", "pipe:1",
  ]);
}

test("compare only the five required screens, on generated fixtures", () => {
  const cwd = mkdtempSync(join(tmpdir(), "nutriterm-visual-"));
  mkdirSync(join(cwd, "reference"));
  mkdirSync(join(cwd, "candidate"));
  const image = png("100x100");
  const command = fileURLToPath(new URL("./compare.mjs", import.meta.url));
  function run(code, ...args) {
    const { status, stdout, stderr } = spawnSync(process.execPath, [
      command, "reference", "candidate", ...args,
    ], { cwd, encoding: "utf8" });
    assert.equal(status, code, stdout + stderr);
    return JSON.parse(stdout);
  }

  assert(run(1).results.every(item => item.missingReference && item.missingCandidate));
  for (const name of ["diary", "nutrients", "profile", "trends", "settings"]) {
    const put = (dir, data) => writeFileSync(join(cwd, dir, name + ".png"), data, { flag: "wx" });
    put("reference", image);
    if (name !== "settings") put("candidate", image);
  }
  assert(run(1).results.find(item => item.name === "settings.png").missingCandidate);
  writeFileSync(join(cwd, "candidate/settings.png"), png("100x100", "4:4"), { flag: "wx" });
  const within = run(0);
  assert(within.pass);
  assert.equal(within.results.find(item => item.name === "settings.png").changed, 16);
  assert(!run(1, "0").pass);
  assert(!run(2, "NaN").pass);

  // Only mutate this test's freshly created candidate files.
  writeFileSync(join(cwd, "candidate/trends.png"), png("102x100"));
  writeFileSync(join(cwd, "candidate/profile.png"), png("100x100", "10:10"));
  writeFileSync(join(cwd, "candidate/diary.png"), "not a PNG");
  const failures = run(1).results.filter(item => !item.pass);
  assert.equal(failures.length, 3);
  assert.deepEqual(failures.find(item => item.name === "trends.png").candidateSize, [102, 100]);
  assert.equal(failures.find(item => item.name === "profile.png").changedPercent, 1);
  assert.equal(failures.find(item => item.name === "diary.png").error, "Invalid PNG");
});
