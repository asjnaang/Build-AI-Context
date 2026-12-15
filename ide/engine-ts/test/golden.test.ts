import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { exportCatalog } from "../src/write.ts";
import { generateGraph } from "../src/graph.ts";
import { generateFiletree } from "../src/filetree.ts";
import { scan } from "../src/scan.ts";
import { select } from "../src/select.ts";

const here = path.dirname(fileURLToPath(import.meta.url));
const workspace = path.resolve(here, "../../testdata/workspaces/small-py");
const golden = path.resolve(here, "../../testdata/golden/small-py");
const forcedPathsWorkspace = path.resolve(here, "../../testdata/workspaces/forced-paths");
const forcedPathsGolden = path.resolve(here, "../../testdata/golden/forced-paths");

function normalize(text: string, projectRoot: string): string {
  return text
    .replace(/\d{8}T\d{6}Z/g, "TIMESTAMP")
    .replace(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|\+00:00)/g, "TIMESTAMP")
    .replaceAll(projectRoot, "PROJECT_ROOT");
}

test("filetree matches golden", async () => {
  const catalog = await scan(workspace, { includeSecretFiles: false });
  const actual = generateFiletree(catalog.files, catalog.workspace);
  const expected = readFileSync(path.join(golden, "filetree.txt"), "utf8");
  assert.equal(actual, expected);
});

test("graph txt matches golden", async () => {
  const catalog = await scan(workspace, { includeSecretFiles: false });
  const actual = generateGraph(catalog.files, catalog.workspace, "txt");
  const expected = readFileSync(path.join(golden, "graph.txt"), "utf8");
  assert.equal(actual, expected);
});

test("export bundle body matches golden", async () => {
  const catalog = await scan(workspace, { includeSecretFiles: false });
  const selection = select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] });
  const dir = mkdtempSync(path.join(tmpdir(), "baic-"));
  try {
    const result = await exportCatalog(catalog, selection, {
      outputDir: dir,
      maxFileLines: 3000,
      redact: false,
      projectOverview: false,
      updateGitignore: false,
      transport: "text",
    });
    const bundle = readFileSync(result.bundlePaths[0], "utf8");
    const expected = readFileSync(path.join(golden, "bundle.txt"), "utf8");
    assert.equal(normalize(bundle, catalog.workspace), expected);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("absolute ignored path export matches the Python CLI golden", async () => {
  const alpha = path.join(forcedPathsWorkspace, "outputs", "alpha");
  const beta = path.join(forcedPathsWorkspace, "outputs", "beta");
  const catalog = await scan(forcedPathsWorkspace, {
    includeSecretFiles: false,
    forceIgnoredPaths: [alpha, beta],
  });
  const baseSelection = select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] });
  const selection = {
    ...baseSelection,
    metadata: {
      ...baseSelection.metadata,
      selectionMode: "all",
      selectedPaths: ["outputs/alpha", "outputs/beta"],
      excludedPaths: [],
      excludedFormats: [],
    },
  };
  const dir = mkdtempSync(path.join(tmpdir(), "baic-"));
  try {
    const result = await exportCatalog(catalog, selection, {
      outputDir: dir,
      maxFileLines: 3000,
      redact: false,
      projectOverview: false,
      updateGitignore: false,
      transport: "text",
    });
    const bundle = normalize(readFileSync(result.bundlePaths[0], "utf8"), catalog.workspace);
    const manifest = normalize(readFileSync(result.manifestPath, "utf8"), catalog.workspace);
    const prompt = normalize(readFileSync(result.promptPath, "utf8"), catalog.workspace);
    assert.equal(bundle, readFileSync(path.join(forcedPathsGolden, "bundle.txt"), "utf8"));
    assert.equal(manifest, readFileSync(path.join(forcedPathsGolden, "manifest.json"), "utf8"));
    assert.equal(prompt, readFileSync(path.join(forcedPathsGolden, "prompt.md"), "utf8"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

const binaryWorkspace = path.resolve(here, "../../testdata/workspaces/binary-formats");
const binaryGolden = path.resolve(here, "../../testdata/golden/binary-formats");

for (const binaryPolicy of ["include", "compressed-only"] as const) {
  test(`binary formats under ${binaryPolicy} policy match the Python CLI golden`, async () => {
    const catalog = await scan(binaryWorkspace, { includeSecretFiles: false });
    const base = select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] });
    const selection = { ...base, metadata: { ...base.metadata, selectionMode: "all", excludedPaths: [], excludedFormats: [] } };
    const dir = mkdtempSync(path.join(tmpdir(), "baic-"));
    try {
      const result = await exportCatalog(catalog, selection, {
        outputDir: dir,
        maxFileLines: 3000,
        redact: false,
        projectOverview: false,
        updateGitignore: false,
        transport: "text",
        binaryPolicy,
      });
      const manifest = normalize(readFileSync(result.manifestPath, "utf8"), catalog.workspace);
      assert.equal(manifest, readFileSync(path.join(binaryGolden, `${binaryPolicy}-manifest.json`), "utf8"));
      const bundle = normalize(readFileSync(result.bundlePaths[0], "utf8"), catalog.workspace);
      assert.equal(bundle, readFileSync(path.join(binaryGolden, `${binaryPolicy}-bundle.txt`), "utf8"));
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
}
