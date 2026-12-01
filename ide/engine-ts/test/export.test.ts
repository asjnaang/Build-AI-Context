import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { updateGitignore } from "../src/gitignore.ts";
import { scan } from "../src/scan.ts";
import { select } from "../src/select.ts";
import { exportCatalog, writeStandaloneFiletree, writeStandaloneGraph } from "../src/write.ts";
import type { SourceFile } from "../src/types.ts";

function tempWorkspace(): string {
  const dir = mkdtempSync(path.join(tmpdir(), "baic-ws-"));
  writeFileSync(path.join(dir, "small.py"), "print(1)\n");
  return dir;
}

function bigPy(dir: string, lines = 3000): void {
  writeFileSync(path.join(dir, "big.py"), Array.from({ length: lines }, () => "x").join("\n") + "\n");
}

test("checked oversized file is written when skip is disabled", async () => {
  const dir = tempWorkspace();
  try {
    bigPy(dir);
    const catalog = await scan(dir, { includeSecretFiles: false });
    const big = catalog.files.find((f) => f.relPath === "big.py");
    assert.ok(big);
    const out = mkdtempSync(path.join(tmpdir(), "baic-out-"));
    const result = await exportCatalog(
      catalog,
      { files: [big as SourceFile], metadata: select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] }).metadata },
      {
        outputDir: out,
        maxFileLines: 0,
        redact: false,
        projectOverview: false,
        updateGitignore: false,
        transport: "text",
      },
    );
    const bundle = readFileSync(result.bundlePaths[0], "utf8");
    assert.ok(bundle.includes("===== BEGIN FILE: big.py ====="));
    assert.ok(!result.skippedDuringPack.some((s) => s.reason === "large_file_exceeds_skip_threshold"));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("canceled export does not patch gitignore", async () => {
  const dir = tempWorkspace();
  try {
    const original = "*.pyc\nexported_sources*/\n";
    writeFileSync(path.join(dir, ".gitignore"), original);
    const catalog = await scan(dir, { includeSecretFiles: false });
    const selection = select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] });
    await exportCatalog(catalog, selection, {
      maxFileLines: 3000,
      redact: false,
      projectOverview: false,
      updateGitignore: true,
      isCanceled: () => true,
    }).then(
      () => {
        throw new Error("expected cancel");
      },
      () => {
        /* canceled */
      },
    );
    assert.equal(readFileSync(path.join(dir, ".gitignore"), "utf8"), original);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("default export writes under .gen_files and ignores that folder like the CLI", async () => {
  const dir = tempWorkspace();
  try {
    writeFileSync(
      path.join(dir, ".gitignore"),
      "*.pyc\nexported_sources*/\n*_file_tree_*.txt\n*_code_graph_*.txt\n*_code_graph_*.json\n",
    );
    const catalog = await scan(dir, { includeSecretFiles: false });
    const selection = select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] });
    const result = await exportCatalog(catalog, selection, {
      maxFileLines: 3000,
      redact: false,
      projectOverview: false,
      updateGitignore: true,
    });
    const project = path.basename(dir);
    assert.equal(path.dirname(result.outputDir), path.join(dir, ".gen_files"));
    assert.match(path.basename(result.outputDir), new RegExp(`^exported_sources_${project}_\\d{8}T\\d{6}Z$`));
    assert.ok(existsSync(path.join(result.outputDir, "baic_prompt.md")));
    assert.ok(existsSync(result.bundlePaths[0]));
    assert.equal(existsSync(path.join(dir, path.basename(result.outputDir))), false);
    const lines = readFileSync(path.join(dir, ".gitignore"), "utf8").split("\n");
    assert.ok(lines.includes("*.pyc"));
    assert.equal(lines.filter((line) => line === ".gen_files/**").length, 1);
    assert.equal(lines.includes("exported_sources*/"), false);
    assert.equal(lines.includes("*_file_tree_*.txt"), false);
    assert.equal(lines.includes("*_code_graph_*.txt"), false);
    assert.equal(lines.includes("*_code_graph_*.json"), false);

    const tree = writeStandaloneFiletree(catalog, true);
    const graph = writeStandaloneGraph(catalog, "txt", true);
    assert.equal(path.dirname(tree), path.join(dir, ".gen_files"));
    assert.equal(path.dirname(graph), path.join(dir, ".gen_files"));
    assert.equal(readFileSync(path.join(dir, ".gitignore"), "utf8").split("\n").filter((line) => line === ".gen_files/**").length, 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("gitignore update does not create a file and is idempotent", () => {
  const dir = tempWorkspace();
  try {
    updateGitignore(dir, "unused");
    assert.equal(existsSync(path.join(dir, ".gitignore")), false);
    writeFileSync(path.join(dir, ".gitignore"), "*.pyc\n");
    updateGitignore(dir, "unused");
    const first = readFileSync(path.join(dir, ".gitignore"), "utf8");
    updateGitignore(dir, "unused");
    assert.equal(readFileSync(path.join(dir, ".gitignore"), "utf8"), first);
    assert.equal(first.split("\n").filter((line) => line === ".gen_files/**").length, 1);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("relative outputDir resolves under workspace", async () => {
  const dir = tempWorkspace();
  try {
    const catalog = await scan(dir, { includeSecretFiles: false });
    const selection = select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] });
    const result = await exportCatalog(catalog, selection, {
      outputDir: "nested-out",
      maxFileLines: 3000,
      redact: false,
      projectOverview: false,
      updateGitignore: false,
    });
    assert.equal(result.outputDir, path.join(dir, "nested-out"));
    assert.ok(existsSync(path.join(dir, "nested-out")));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("manifest skip_secret_like_files is false when includeSecretFiles is true", async () => {
  const dir = tempWorkspace();
  try {
    writeFileSync(path.join(dir, ".env"), "SECRET=1\n");
    const catalog = await scan(dir, { includeSecretFiles: true });
    const selection = select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] });
    const out = mkdtempSync(path.join(tmpdir(), "baic-out-"));
    const result = await exportCatalog(catalog, selection, {
      outputDir: out,
      maxFileLines: 3000,
      redact: false,
      projectOverview: false,
      updateGitignore: false,
      includeSecretFiles: true,
    });
    const manifest = JSON.parse(readFileSync(result.manifestPath, "utf8")) as { skip_secret_like_files: boolean };
    assert.equal(manifest.skip_secret_like_files, false);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
