import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { scan } from "../src/scan.ts";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../testdata/workspaces/small-py");
const forcedPathsRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../testdata/workspaces/forced-paths");

test("scan finds supported files and skips secrets and excluded dirs", async () => {
  const catalog = await scan(root, { includeSecretFiles: false });
  const rels = catalog.files.map((f) => f.relPath);
  assert.ok(rels.includes("main.py"));
  assert.ok(rels.includes("src/util.py"));
  assert.ok(rels.includes("README.md"));
  assert.ok(!rels.some((r) => r.includes("node_modules")));
  assert.ok(!rels.includes(".env"));
  assert.equal(catalog.files.find((f) => f.relPath === "main.py")?.category, "python");
});

test("absolute forced paths include several ignored directories under the workspace", async () => {
  const alpha = path.join(forcedPathsRoot, "outputs", "alpha");
  const beta = path.join(forcedPathsRoot, "outputs", "beta");
  const catalog = await scan(forcedPathsRoot, {
    includeSecretFiles: false,
    forceIgnoredPaths: [alpha, beta],
    forceIncludeFormats: [".sqlite3"],
  });
  const ignored = catalog.files.map((file) => file.relPath).filter((rel) => rel.startsWith("outputs/"));
  assert.deepEqual(ignored, [
    "outputs/alpha/alpha.py",
    "outputs/beta/beta.py",
    "outputs/beta/cache.sqlite3",
  ]);
});

test("latin-1 encoded file is readable", async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "baic-enc-"));
  try {
    writeFileSync(path.join(dir, "latin.py"), Buffer.from([0x23, 0x20, 0x63, 0x61, 0x66, 0xe9, 0x0a]));
    const catalog = await scan(dir, { includeSecretFiles: false });
    const file = catalog.files.find((f) => f.relPath === "latin.py");
    assert.ok(file);
    assert.equal(file.lines[0], "# café");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("forcing a normal folder leaves its ignored folders out until one is listed", async () => {
  for (const pattern of ["app/out/", "app/out/*", "app/out/**"]) {
    const dir = mkdtempSync(path.join(tmpdir(), "baic-force-"));
    try {
      mkdirSync(path.join(dir, "app/out"), { recursive: true });
      writeFileSync(path.join(dir, ".gitignore"), `${pattern}\n`);
      writeFileSync(path.join(dir, "app/main.py"), "a = 1\n");
      writeFileSync(path.join(dir, "app/out/run.json"), "{}\n");
      const forced = async (...paths: string[]) =>
        (await scan(dir, { includeSecretFiles: false, forceIgnoredPaths: paths })).files.map((f) => f.relPath).sort();
      assert.deepEqual(await forced("app", path.join(dir, "..")), ["app/main.py"]);
      assert.deepEqual(await forced("app", "app/out"), ["app/main.py", "app/out/run.json"]);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  }
});
