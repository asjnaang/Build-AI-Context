import {
  availableFormats,
  categoryChecked,
  searchResults,
  selectionFiles,
  unmatchedPaths,
  visibleFileTree,
  type FileTreeEntry,
  type HostState,
} from "./state.ts";
import { unmatchedPathsNote } from "../../engine-ts/src/pathInput.ts";

export type PanelSettings = {
  transport: string;
  task: string;
  forceBundle: boolean;
  forceIgnored: boolean;
  forceIgnoredPaths: string;
  version?: string;
  split: boolean;
  excludePaths: string;
  excludeFormats: string;
  forceIncludeFormats: string;
};

export type PanelCategory = {
  id: string;
  label: string;
  count: number;
  checked: boolean;
};

export type PanelSnapshot = {
  catalogReady: boolean;
  catalogStatus: "loading" | "retry" | "noFolder";
  exporting: boolean;
  searchQuery: string;
  formatFilter: string;
  formats: string[];
  resultCount: number;
  selectedCount: number;
  oversizedCount: number;
  pathsNote: string;
  transport: string;
  task: string;
  transportLabel: string;
  selectAllChecked: boolean;
  selectAllMixed: boolean;
  files: FileTreeEntry[];
  categories: PanelCategory[];
  keywords: string;
  filename: string;
  paths: string;
  forceBundle: boolean;
  forceIgnored: boolean;
  ignoredPaths: string;
  version: string;
  split: boolean;
  excludePaths: string;
  excludeFormats: string;
  extraFormats: string;
  lastExportDir?: string;
  lastPromptPath?: string;
  manifestPath?: string;
  status: string;
};

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

function attr(value: string): string {
  return escapeHtml(value);
}

export function panelSnapshot(
  state: HostState,
  settings: PanelSettings,
  catalogStatus: PanelSnapshot["catalogStatus"] = "loading",
): PanelSnapshot {
  const results = searchResults(state);
  const selected = selectionFiles(state);
  const oversized = results.filter((file) => file.lineCount >= state.maxFileLines && state.maxFileLines > 0);
  const transport = settings.transport || "tar-gz";
  const counts = new Map<string, number>();
  for (const file of state.catalog?.files ?? []) {
    counts.set(file.category, (counts.get(file.category) ?? 0) + 1);
  }
  const categories = [...counts.entries()]
    .filter(([, count]) => count > 0)
    .sort((a, b) => (a[0] < b[0] ? -1 : 1))
    .map(([id, count]) => ({
      id,
      label: id.replaceAll("_", " "),
      count,
      checked: categoryChecked(state, id),
    }));
  const checkedCount = results.filter((file) => state.checked.has(file.relPath)).length;
  return {
    catalogStatus,
    catalogReady: Boolean(state.catalog),
    exporting: state.exporting === true,
    searchQuery: state.searchQuery,
    formatFilter: state.formatFilter,
    formats: availableFormats(state),
    resultCount: results.length,
    selectedCount: selected.length,
    oversizedCount: oversized.length,
    pathsNote: unmatchedPathsNote(unmatchedPaths(state), settings.forceIgnored),
    transport,
    task: settings.task,
    transportLabel: transport === "tar-gz" ? "gzip" : "text",
    selectAllChecked: results.length > 0 && checkedCount === results.length,
    selectAllMixed: checkedCount > 0 && checkedCount < results.length,
    files: visibleFileTree(state),
    categories,
    keywords: state.filters.keywords.join(" "),
    filename: state.filters.nameFilters.join(", "),
    paths: state.filters.paths.join(", "),
    forceBundle: settings.forceBundle,
    forceIgnored: settings.forceIgnored,
    ignoredPaths: settings.forceIgnoredPaths,
    version: settings.version ?? "",
    split: settings.split,
    excludePaths: settings.excludePaths,
    excludeFormats: settings.excludeFormats ?? "",
    extraFormats: settings.forceIncludeFormats,
    lastExportDir: state.lastExportDir,
    lastPromptPath: state.lastPromptPath,
    manifestPath: state.manifestPath,
    status: state.catalog
      ? `${results.length} results · ${selected.length} selected · ${transport === "tar-gz" ? "gzip" : "text"}`
      : { loading: "Cataloging this folder…", retry: "Catalog unavailable", noFolder: "No folder open" }[catalogStatus],
  };
}

function renderTree(entries: FileTreeEntry[], filtering: boolean, depth = 0): string {
  return entries
    .map((entry) => {
      if (entry.kind === "dir") {
        const open = filtering || depth === 0 ? " open" : "";
        return `<details class="dir" data-path="${attr(entry.relPath)}"${open}><summary>${escapeHtml(entry.name)}</summary>${renderTree(entry.children, filtering, depth + 1)}</details>`;
      }
      const large = entry.oversized ? ` <span class="warning">large</span>` : "";
      return `<label class="file"><input type="checkbox" data-path="${attr(entry.relPath)}" ${entry.checked ? "checked" : ""}/> <span class="file-name" title="${attr(entry.relPath)}">${escapeHtml(entry.name)}</span>${large}</label>`;
    })
    .join("");
}

export function panelMarkup(snapshot: PanelSnapshot): string {
  const formats = [`<option value="">All formats</option>`]
    .concat(
      snapshot.formats.map(
        (format) =>
          `<option value="${attr(format)}"${snapshot.formatFilter === format ? " selected" : ""}>${escapeHtml(format)}</option>`,
      ),
    )
    .join("");
  const categories =
    snapshot.categories.length === 0
      ? `<span class="hint">All supported</span>`
      : snapshot.categories
          .map(
            (category) =>
              `<label class="chip"><input type="checkbox" data-category="${attr(category.id)}" ${category.checked ? "checked" : ""}/> ${escapeHtml(category.label)}</label>`,
          )
          .join("");
  const last = snapshot.lastExportDir
    ? `<button type="button" class="link" data-action="openFolder">Reveal output</button> <button type="button" class="link" data-action="openManifest">Manifest</button> <button type="button" class="link" data-action="openPrompt">Open prompt</button>`
    : "";
  const oversized =
    snapshot.catalogReady && snapshot.oversizedCount > 0
      ? `<div class="hint">${snapshot.oversizedCount} large files start unchecked</div>`
      : "";
  const pathsNote =
    snapshot.catalogReady && snapshot.pathsNote
      ? `<div class="warning" data-section="paths-note" role="alert">${escapeHtml(snapshot.pathsNote)}</div>`
      : "";
  const filtering = Boolean(snapshot.searchQuery || snapshot.formatFilter);
  const empty = snapshot.catalogReady
    ? filtering ? "No files match your search and format." : "No supported files match the current options."
    : {
        loading: "Files will appear here when cataloging finishes.",
        retry: "Refresh the catalog to try again.",
        noFolder: "Open a folder to choose files for export.",
      }[snapshot.catalogStatus];
  const canExport = snapshot.catalogReady ? snapshot.selectedCount > 0 : snapshot.catalogStatus === "loading";
  const openFolder = snapshot.catalogStatus === "noFolder"
    ? `<button type="button" class="link" data-action="openWorkspace">Open folder</button>`
    : "";
  return `
<section data-section="search"><input id="search" type="search" aria-label="Search files" placeholder="Search files…" value="${attr(snapshot.searchQuery)}" /></section>
<section data-section="format" class="option"><label for="format">File format</label><select id="format">${formats}</select></section>
<section data-section="meta" class="meta" role="status">${escapeHtml(snapshot.status)}${oversized}${pathsNote}</section>
<section data-section="export"><button type="button" class="primary" id="export" ${snapshot.exporting || !canExport ? "disabled" : ""}>${snapshot.exporting ? "Exporting…" : snapshot.catalogReady ? `Export ${snapshot.selectedCount} ${snapshot.selectedCount === 1 ? "file" : "files"}` : canExport ? "Export when ready" : "Export"}</button></section>
<section data-section="selectAll" class="actions"><label><input type="checkbox" id="selectAll" ${snapshot.selectAllChecked ? "checked" : ""} ${snapshot.selectAllMixed ? "data-mixed" : ""} ${snapshot.resultCount === 0 ? "disabled" : ""}/> Select all results</label>${filtering ? `<button type="button" class="link" data-action="clearSearch">Clear filters</button>` : ""}</section>
<details data-section="files" id="files" open><summary>Files</summary><div class="tree">${snapshot.files.length ? renderTree(snapshot.files, filtering) : `<div class="hint">${empty}</div>${openFolder}`}</div></details>
<section data-section="actions" class="actions"><button type="button" class="link" id="refresh">Refresh</button><button type="button" class="link" id="restore">Restore gzip</button></section>
<details data-section="options" id="options"><summary>Export options</summary>
  <div class="option"><label for="transport">Package</label><select id="transport"><option value="tar-gz"${snapshot.transport === "tar-gz" ? " selected" : ""}>gzip</option><option value="text"${snapshot.transport === "text" ? " selected" : ""}>text</option></select></div>
  <div class="option"><label for="task">Task</label><input id="task" value="${attr(snapshot.task)}" /></div>
  <div class="option categories"><span>Categories</span><div class="chips">${categories}</div></div>
  <div class="option"><label for="keywords">Keywords</label><input id="keywords" value="${attr(snapshot.keywords)}" /></div>
  <div class="option"><label for="filename">Filename</label><input id="filename" value="${attr(snapshot.filename)}" /></div>
  <div class="option"><label for="paths">Paths</label><input id="paths" value="${attr(snapshot.paths)}" /></div>
  <details class="advanced" id="advanced"><summary>Advanced options</summary>
    <label class="chip"><input type="checkbox" id="forceBundle" ${snapshot.forceBundle ? "checked" : ""}/> Include large files</label>
    <label class="chip"><input type="checkbox" id="forceIgnored" ${snapshot.forceIgnored ? "checked" : ""}/> Include ignored paths</label>
    <div class="option"><label for="ignoredPaths">Ignored paths to add</label><input id="ignoredPaths" aria-label="Ignored paths to add" placeholder="outputs/cache/,generated/" value="${attr(snapshot.ignoredPaths)}" /></div>
    <label class="chip"><input type="checkbox" id="split" ${snapshot.split ? "checked" : ""}/> Split gzip payloads</label>
    <input id="excludePaths" aria-label="Exclude paths" placeholder="Exclude paths" value="${attr(snapshot.excludePaths)}" />
    <input id="excludeFormats" aria-label="Exclude formats" placeholder="Exclude formats (.pdf, .md)" value="${attr(snapshot.excludeFormats)}" />
    <input id="extraFormats" aria-label="Extra formats" placeholder="Extra formats (.sqlite3)" value="${attr(snapshot.extraFormats)}" />
  </details>
</details>
<section data-section="lastExport" class="actions"${last ? "" : " hidden"}>${last}</section>
<footer data-section="version" class="meta version">Build AI Context v${escapeHtml(snapshot.version)}</footer>
`.trim();
}
