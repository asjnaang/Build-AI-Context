import assert from "node:assert/strict";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { scan } from "../../engine-ts/src/scan.ts";
import { applyScan, createState } from "../src/state.ts";
import { panelMarkup, panelSnapshot, type PanelSettings } from "../src/panelModel.ts";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../testdata/workspaces/small-py");

const settings: PanelSettings = {
  transport: "tar-gz",
  task: "",
  forceBundle: false,
  forceIgnored: false,
  forceIgnoredPaths: "",
  split: false,
  excludePaths: "",
  forceIncludeFormats: "",
};

function headingOrder(html: string): string[] {
  const labels = [...html.matchAll(/data-section="([^"]+)"/g)].map((m) => m[1]);
  return labels;
}

test("export-first panel lists search, format, export, files, options, last export in that order", async () => {
  const catalog = await scan(root, { includeSecretFiles: false });
  const state = createState();
  applyScan(state, catalog);
  const snap = panelSnapshot(state, settings);
  const html = panelMarkup(snap);
  assert.deepEqual(headingOrder(html), [
    "search",
    "format",
    "meta",
    "export",
    "selectAll",
    "files",
    "actions",
    "options",
    "lastExport",
    "version",
  ]);
  assert.match(html, /Search files/);
  assert.match(html, /File format/);
  assert.match(html, /Export \d+ files/);
  assert.match(html, /Select all results/);
  assert.match(html, /Restore gzip/);
  assert.match(html, /<details[^>]*id="files"[^>]*open>/);
  assert.match(html, /<summary>Files<\/summary>/);
  assert.match(html, /<summary>Export options<\/summary>/);
  assert.match(html, /id="ignoredPaths" aria-label="Ignored paths to add"/);
  assert.match(html, /Paths<\/label><input id="paths"/);
  assert.doesNotMatch(html, /No export yet/);
  assert.equal(snap.transportLabel, "gzip");
  assert.ok(snap.selectedCount > 0);
  assert.ok(html.includes("README.md"));
});

test("additive ignored paths have a separate value from the Selection Paths filter", async () => {
  const state = createState();
  applyScan(state, await scan(root, { includeSecretFiles: false }));
  state.filters.paths = ["src"];
  const html = panelMarkup(panelSnapshot(state, { ...settings, forceIgnoredPaths: "outputs/a outputs/b" }));
  assert.match(html, /id="paths" value="src"/);
  assert.match(html, /id="ignoredPaths"[^>]*value="outputs\/a outputs\/b"/);
});

test("select-all checkbox reflects whether every visible result is checked", async () => {
  const catalog = await scan(root, { includeSecretFiles: false });
  const state = createState();
  applyScan(state, catalog);
  const all = panelSnapshot(state, settings);
  assert.equal(all.selectAllChecked, true);
  assert.equal(all.selectAllMixed, false);
  state.checked.delete(state.checked.values().next().value!);
  assert.equal(panelSnapshot(state, settings).selectAllMixed, true);
  state.checked.clear();
  const none = panelSnapshot(state, settings);
  assert.equal(none.selectAllChecked, false);
  assert.match(panelMarkup(none), /Export 0 files/);
});

test("empty states offer the action that fits the catalog and filters", async () => {
  const state = createState();
  assert.match(panelMarkup(panelSnapshot(state, settings, "noFolder")), /data-action="openWorkspace"/);
  assert.match(panelMarkup(panelSnapshot(state, settings, "retry")), /Refresh the catalog to try again/);
  applyScan(state, await scan(root, { includeSecretFiles: false }));
  state.searchQuery = "unmatched-file";
  const html = panelMarkup(panelSnapshot(state, settings));
  assert.match(html, /data-action="clearSearch"/);
  assert.match(html, /No files match your search and format/);
  assert.match(html, /id="selectAll"\s+disabled/);
});

test("export progress disables duplicate submission and success offers output actions", async () => {
  const state = createState();
  applyScan(state, await scan(root, { includeSecretFiles: false }));
  state.exporting = true;
  assert.match(panelMarkup(panelSnapshot(state, settings)), /id="export" disabled>Exporting…/);
  state.exporting = false;
  state.lastExportDir = "/tmp/example";
  state.lastPromptPath = "/tmp/example/baic_prompt.md";
  const html = panelMarkup(panelSnapshot(state, settings));
  assert.match(html, />Reveal output</);
  assert.match(html, />Open prompt</);
});

test("the panel footer shows the running extension version", async () => {
  const state = createState();
  applyScan(state, await scan(root, { includeSecretFiles: false }));
  const html = panelMarkup(panelSnapshot(state, { ...settings, version: "9.8.7" }));
  assert.match(html, /<footer data-section="version"[^>]*>Build AI Context v9\.8\.7<\/footer>/);
  assert.equal(headingOrder(html).at(-1), "version");
});
