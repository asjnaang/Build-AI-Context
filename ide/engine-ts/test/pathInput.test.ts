import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { forcedScanPaths, splitPathInput, unmatchedPathsNote } from "../src/pathInput.ts";

const testdata = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../testdata");
const spec = JSON.parse(readFileSync(path.join(testdata, "path-input-cases.json"), "utf8"));
const ws = path.join(testdata, spec.workspace);
const fill = (text: string) => text.replaceAll("{ws}", ws);

for (const c of spec.cases) {
  test(`splitPathInput: ${c.name}`, () => {
    assert.deepEqual(splitPathInput(fill(c.input), ws), c.expected.map(fill));
  });
}

test("forcedScanPaths adds pasted Paths to the saved setting, and nothing when unticked", () => {
  const alpha = path.join(ws, "outputs/alpha");
  const beta = path.join(ws, "outputs/beta");
  assert.deepEqual(forcedScanPaths(true, alpha, [alpha, beta], ws), [alpha, beta]);
  assert.deepEqual(forcedScanPaths(true, "", [beta], ws), [beta]);
  assert.deepEqual(forcedScanPaths(false, alpha, [beta], ws), []);
});

test("unmatchedPathsNote names the paths and the fix", () => {
  assert.equal(unmatchedPathsNote([], false), "");
  assert.match(unmatchedPathsNote(["outputs/x"], false), /^1 path matched no files: outputs\/x\. Git-ignored folders need Include ignored paths\.$/);
  assert.match(unmatchedPathsNote(["a", "b"], true), /^2 paths matched no files: a, b\. Check/);
});
