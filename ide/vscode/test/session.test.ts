import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { EngineError } from "../src/engine.ts";
import { restoreExport, ROW_WINDOW, WorkspaceSession } from "../src/session.ts";
import { files, openSession, scanDefaults, startEngine, tempWorkspace, workspaces } from "./support.ts";

const smallPy = path.join(workspaces, "small-py");
const lines = (count: number) => "x\n".repeat(count);
const exportDefaults = {
  outputDir: "", transport: "tar-gz", noSplit: false, redact: false, forceBundle: false, binaryPolicy: "include", task: "",
  projectOverview: false, graph: "", includeSecretFiles: false, updateGitignore: false,
};

test("after a scan, files are checked and grouped by folder", async (t) => {
  const session = await openSession(t, smallPy);
  assert.ok(files(session, true).includes("main.py"));
  assert.ok(session.rows.rows.some((row) => row.folder && row.relPath === "src" && row.open));
  assert.ok(files(session).includes("src/util.py"));
});

test("search and file format compose before select all and export", async (t) => {
  const session = await openSession(t, smallPy);
  assert.ok(session.counts?.formats.includes(".py"));
  await session.setVisibleChecked(false);
  await session.setSearch("src");
  await session.setFormat(".py");
  assert.deepEqual(files(session), ["src/util.py"]);
  await session.setVisibleChecked(true);
  await session.setSearch("python");
  assert.deepEqual(files(session).sort(), ["main.py", "src/util.py"]);
  assert.deepEqual(files(session, true), ["src/util.py"]);
  assert.equal(session.counts?.checked, 1);
});

test("categories switch off one by one down to no files", async (t) => {
  const session = await openSession(t, smallPy);
  await session.toggleCategory("python");
  assert.ok(!files(session).includes("main.py"));
  assert.equal(session.categoryChecked("python"), false);
  for (const { name } of session.counts!.categories) if (name !== "python") await session.toggleCategory(name);
  assert.equal(session.counts?.visible, 0);
  await session.toggleCategory("python");
  assert.ok(files(session, true).includes("main.py"));
});

test("a large file starts unchecked, and checking it exports it whole", async (t) => {
  const root = tempWorkspace(t, { "ws/small.py": "print(1)\n", "ws/big.py": lines(3000) });
  const session = await openSession(t, path.join(root, "ws"), { transport: "text" });
  assert.deepEqual(files(session, true), ["small.py"]);
  assert.equal(session.counts?.oversized, 1);
  await session.toggleFile("big.py", true);
  const out = path.join(root, "out");
  await session.export({ ...exportDefaults, transport: "text", outputDir: out });
  const bundle = readdirSync(out).find((name) => name.includes("_bundle_001"))!;
  assert.match(readFileSync(path.join(out, bundle), "utf8"), /===== BEGIN FILE: big\.py =====/);
  // "Include large files" lifts the limit; switching it off unchecks the file again.
  await session.applyFilters({ maxFileLines: 0 });
  assert.deepEqual(files(session, true).sort(), ["big.py", "small.py"]);
  await session.applyFilters({ maxFileLines: 3000 });
  assert.deepEqual(files(session, true), ["small.py"]);
});

test("filename filter narrows the files", async (t) => {
  const session = await openSession(t, smallPy);
  await session.applyFilters({ filename: "util" });
  assert.deepEqual(files(session), ["src/util.py"]);
});

test("Paths with space-separated absolute ignored folders list their files", async (t) => {
  const ws = path.join(workspaces, "forced-paths");
  const session = new WorkspaceSession(startEngine(t), ws);
  const paths = `${path.join(ws, "outputs/alpha")} ${path.join(ws, "outputs/beta")}`;
  await session.applyFilters({ paths });
  await session.open({ ...scanDefaults, forcedPaths: paths, forceIncludeFormats: [".sqlite3"] });
  await session.setSearch("outputs");
  assert.deepEqual(files(session, true), ["outputs/alpha/alpha.py", "outputs/beta/beta.py", "outputs/beta/cache.sqlite3"]);
});

test("adding the same path twice keeps one entry", async (t) => {
  const session = await openSession(t, smallPy);
  await session.addPath("src/util.py");
  await session.addPath("src/util.py");
  assert.equal(session.filters.paths, "src/util.py");
  assert.deepEqual(files(session, true), ["src/util.py"]);
});

test("a gzip export restores the exported files", async (t) => {
  const root = tempWorkspace(t, { "ws/a.py": "a\n", "ws/b/c.md": "c\n", "ws/skip.py": "s\n" });
  const session = await openSession(t, path.join(root, "ws"));
  await session.toggleFile("skip.py", false);
  const stages: string[] = [];
  const result = await session.export(exportDefaults, { onProgress: (message) => stages.push(message) });
  assert.equal(result.filesExported, 2);
  assert.equal(session.lastExport?.manifestPath, result.manifestPath);
  assert.ok(stages.includes("Writing export"));
  const dest = path.join(root, "dest");
  assert.equal((await restoreExport(startEngine(t), result.outputDir, dest, false)).restoredCount, 2);
  assert.equal(readFileSync(path.join(dest, "b/c.md"), "utf8"), "c\n");
  assert.ok(!existsSync(path.join(dest, "skip.py")));
  await assert.rejects(restoreExport(startEngine(t), result.outputDir, dest, false), /^Error: Output is not empty/);
});

test("changing the package type keeps the ticks, other scans start over", async (t) => {
  const session = await openSession(t, smallPy);
  await session.toggleFile("main.py", false);
  await session.open({ ...scanDefaults, transport: "text" }, true);
  assert.ok(!files(session, true).includes("main.py"));
  await session.open(scanDefaults);
  assert.ok(files(session, true).includes("main.py"));
});

test("a refused filter leaves the last selection in place", async (t) => {
  const session = await openSession(t, smallPy);
  const before = session.counts;
  await assert.rejects(session.applyFilters({ categories: ["cobol"], categoriesConstrained: true }), EngineError);
  assert.deepEqual(session.counts, before);
  assert.equal(session.filters.categoriesConstrained, false);
});

test("only a window of rows is loaded, and scrolling moves it", async (t) => {
  const content = Object.fromEntries(Array.from({ length: 500 }, (_, i) => [`f${String(i).padStart(3, "0")}.py`, "x\n"]));
  const session = await openSession(t, tempWorkspace(t, content));
  assert.equal(session.rows.total, 500);
  assert.equal(session.rows.rows.length, ROW_WINDOW);
  await session.showRows(400);
  assert.equal(files(session)[0], "f400.py");
  // A search that leaves fewer rows goes back to the top.
  await session.setSearch("f00");
  assert.equal(session.rows.offset, 0);
  assert.equal(session.rows.rows.length, 10);
});

test("the newest of two scans decides what the panel shows", async (t) => {
  const session = await openSession(t, smallPy);
  await session.toggleFile("main.py", false);
  const older = session.open({ ...scanDefaults, excludePaths: "src" });
  const newer = session.open({ ...scanDefaults, transport: "text" }, true);
  await Promise.all([older, newer]);
  assert.ok(files(session).includes("src/util.py"));
  const { options } = session as unknown as { options: { transport: string } };
  assert.equal(options.transport, "text");
});
