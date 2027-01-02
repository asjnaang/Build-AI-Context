import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import { runInNewContext } from "node:vm";
import { renderPanelPage } from "../src/panel.ts";
import { pathInside, WorkspaceSession } from "../src/session.ts";
import { panelMarkup, panelSnapshot, rowsMarkup, type PanelSettings } from "../src/panelModel.ts";
import { openSession, scanDefaults, startEngine, workspaces } from "./support.ts";

const root = path.join(workspaces, "small-py");

const settings: PanelSettings = {
  transport: "tar-gz",
  task: "",
  forceBundle: false,
  forceIgnored: false,
  forceIgnoredPaths: "",
  singleFile: false,
  excludePaths: "",
  excludeFormats: "",
  forceIncludeFormats: "",
};

function headingOrder(html: string): string[] {
  const labels = [...html.matchAll(/data-section="([^"]+)"/g)].map((m) => m[1]);
  return labels;
}

test("export-first panel lists folder, search, format, export, files, options, last export in that order", async (t) => {
  const state = await openSession(t, root);
  const snap = panelSnapshot(state, settings);
  const html = panelMarkup(snap);
  assert.deepEqual(headingOrder(html), [
    "folder",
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

test("additive ignored paths have a separate value from the Selection Paths filter", async (t) => {
  const state = await openSession(t, root);
  await state.applyFilters({ paths: "src" });
  const html = panelMarkup(panelSnapshot(state, { ...settings, forceIgnoredPaths: "outputs/a outputs/b" }));
  assert.match(html, /id="paths" value="src"/);
  assert.match(html, /id="ignoredPaths"[^>]*value="outputs\/a outputs\/b"/);
});

test("select-all checkbox reflects whether every visible result is checked", async (t) => {
  const state = await openSession(t, root);
  const all = panelSnapshot(state, settings);
  assert.equal(all.selectAllChecked, true);
  assert.equal(all.selectAllMixed, false);
  await state.toggleFile("main.py", false);
  assert.equal(panelSnapshot(state, settings).selectAllMixed, true);
  await state.setVisibleChecked(false);
  const none = panelSnapshot(state, settings);
  assert.equal(none.selectAllChecked, false);
  assert.match(panelMarkup(none), /Export 0 files/);
});

test("empty states offer the action that fits the catalog and filters", async (t) => {
  const state = new WorkspaceSession(startEngine(t), root);
  assert.match(panelMarkup(panelSnapshot(undefined, settings, "noFolder")), /data-action="openWorkspace"/);
  assert.match(panelMarkup(panelSnapshot(state, settings, "retry")), /Refresh the catalog to try again/);
  await state.open(scanDefaults);
  await state.setSearch("unmatched-file");
  const html = panelMarkup(panelSnapshot(state, settings));
  assert.match(html, /data-action="clearSearch"/);
  assert.match(html, /No files match your search and format/);
  assert.match(html, /id="selectAll"\s+disabled/);
});

test("export progress disables duplicate submission and success offers output actions", async (t) => {
  const state = await openSession(t, root);
  state.exporting = true;
  assert.match(panelMarkup(panelSnapshot(state, settings)), /id="export" disabled>Exporting…/);
  state.exporting = false;
  state.lastExport = {
    outputDir: "/tmp/example", manifestPath: "/tmp/example/m.json", promptPath: "/tmp/example/baic_prompt.md",
    graphPaths: [], filesExported: 1, packages: 1, autoSplitParts: 0, oversized: [],
  };
  const html = panelMarkup(panelSnapshot(state, settings));
  assert.match(html, />Reveal output</);
  assert.match(html, />Open prompt</);
});

test("the panel footer shows the running extension version", async (t) => {
  const state = await openSession(t, root);
  const html = panelMarkup(panelSnapshot(state, { ...settings, version: "9.8.7" }));
  assert.match(html, /<footer data-section="version"[^>]*>Build AI Context v9\.8\.7<\/footer>/);
  assert.equal(headingOrder(html).at(-1), "version");
});

test("pasted Paths with a saved ignored-paths setting select exactly the pasted folders and name the unmatched one", async (t) => {
  const ws = path.join(workspaces, "path-input");
  const out = (name: string) => path.join(ws, "outputs", name);
  const saved = { ...settings, forceIgnored: true, forceIgnoredPaths: out("alpha") };
  // The owner's paste: one path per line, indented, one folder name with a space, one typo.
  const paths = `${out("alpha")}\n  ${out("beta")}\n  ${out("run with space")}\n  ${out("nope")}`;
  const state = new WorkspaceSession(startEngine(t), ws);
  await state.applyFilters({ paths });
  await state.open({ ...scanDefaults, forcedPaths: `${saved.forceIgnoredPaths}\n${paths}` });
  await state.setSearch("outputs"); // a search opens every folder
  const html = panelMarkup(panelSnapshot(state, saved));
  const checked = [...html.matchAll(/data-path="([^"]+)" checked/g)].map((m) => m[1]).sort();
  assert.deepEqual(checked, ["outputs/alpha/alpha.py", "outputs/beta/beta.py", "outputs/run with space/notes.py"]);
  assert.equal(state.counts?.selected, 3);
  assert.match(html, /data-section="paths-note"[^>]*>1 path matched no files: [^<]*outputs\/nope\./);
});

test("no paths note when every pasted path matched", async (t) => {
  const state = await openSession(t, path.join(workspaces, "path-input"));
  await state.applyFilters({ paths: "main.py" });
  assert.doesNotMatch(panelMarkup(panelSnapshot(state, settings)), /paths-note/);
});

test("folder rows open and close, and names are escaped", async (t) => {
  const state = await openSession(t, root);
  assert.match(rowsMarkup(state.rows), /data-folder="src" aria-expanded="true"/);
  await state.toggleFolder("src");
  const closed = rowsMarkup(state.rows);
  assert.match(closed, /data-folder="src" aria-expanded="false"/);
  assert.doesNotMatch(closed, /util\.py/);
  const row = { folder: false, name: '<b>"', relPath: 'a/<b>"', depth: 40, open: false, checked: true, oversized: true };
  const markup = rowsMarkup({ offset: 0, total: 1, rows: [row] });
  assert.match(markup, /class="row file indent-12"><input type="checkbox" data-path="a\/&lt;b&gt;&quot;" checked/);
  assert.match(markup, />large</);
});

test("the folder bar names the working folder and offers a way back only from a chosen one", async (t) => {
  const state = await openSession(t, root);
  const markup = (chosen: boolean, hasProject: boolean) =>
    panelMarkup(panelSnapshot(state, settings, "loading", { root: "/srv/<app>", chosen, hasProject }));
  const project = markup(false, true);
  assert.match(project, /data-action="chooseFolder"[^>]*aria-label="Choose another folder"/);
  assert.match(project, /<strong>&lt;app&gt;<\/strong>/);
  assert.doesNotMatch(project, /Back to current project/);
  const chosen = markup(true, true);
  assert.match(chosen, /data-action="useProject"/);
  assert.match(chosen, /\/srv\/&lt;app&gt;/);
  assert.doesNotMatch(markup(true, false), /Back to current project/);
  const none = panelMarkup(panelSnapshot(undefined, settings, "noFolder", { chosen: false, hasProject: false }));
  assert.match(none, /No folder<.*data-action="chooseFolder"/s);
});

test("only paths inside the working folder can be added", () => {
  const base = path.resolve("work", "app");
  assert.equal(pathInside(base, path.join(base, "src", "a.py")), "src/a.py");
  assert.equal(pathInside(base, path.join(base, "..b", "a.py")), "..b/a.py");
  assert.equal(pathInside(base, base), ".");
  assert.equal(pathInside(base, path.resolve("work", "app2", "a.py")), undefined);
  assert.equal(pathInside(base, path.resolve("work")), undefined);
});

/** The panel page's own script, run against stand-in elements: enough to press, redraw and release. */
function runPanelPage() {
  const page = renderPanelPage({ cspSource: "x" } as never, panelSnapshot(undefined, settings));
  const script = /<script nonce="[^"]+">([\s\S]*)<\/script>/.exec(page)![1];
  const listeners: Record<string, ((event: unknown) => void)[]> = {};
  const element = (): Record<string, unknown> => ({
    value: "", dataset: {}, style: {}, children: [], scrollTop: 0, addEventListener() {}, focus() {}, setSelectionRange() {}, hasAttribute: () => false,
    querySelector: () => element(), querySelectorAll: () => [], closest: () => null
  });
  const drawn: string[] = [];
  const root = Object.defineProperty(element(), "innerHTML", { set: (markup: string) => drawn.push(markup) });
  runInNewContext(script, {
    acquireVsCodeApi: () => ({ postMessage() {} }), setTimeout, CSS: { escape: String },
    document: { activeElement: null, getElementById: (id: string) => (id === "root" ? root : element()) },
    window: { addEventListener: (type: string, listener: (event: unknown) => void) => (listeners[type] ??= []).push(listener) }
  });
  const fire = (type: string, event: unknown = {}) => (listeners[type] ?? []).forEach((listener) => listener(event));
  return { drawn, fire, snapshot: (markup: string) =>
    fire("message", { data: { type: "snapshot", markup, snapshot: { searchQuery: "", formatFilter: "" } } }) };
}

test("a redraw during a mouse press waits for the click, so the pressed button is not replaced", async () => {
  const settled = () => new Promise((resolve) => setTimeout(resolve, 5));
  for (const end of ["pointerup", "pointercancel", "contextmenu", "blur"]) {
    const page = runPanelPage();
    page.snapshot("before");
    assert.deepEqual(page.drawn, ["before"], "no press: drawn at once");
    page.fire("pointerdown", { button: 0 });
    page.snapshot("older");
    page.snapshot("newest");
    assert.deepEqual(page.drawn, ["before"], "pressed: held");
    page.fire(end);
    assert.deepEqual(page.drawn, ["before"], "the click comes right after the release");
    await settled();
    assert.deepEqual(page.drawn, ["before", "newest"], `${end}: only the newest is drawn`);
  }
});
