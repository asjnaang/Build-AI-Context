import type { Rows } from "../../protocol/generated/protocol.ts";
import { unmatchedPathsNote, type WorkspaceSession } from "./session.ts";

export type PanelSettings = {
  transport: string;
  task: string;
  forceBundle: boolean;
  forceIgnored: boolean;
  forceIgnoredPaths: string;
  version?: string;
  singleFile: boolean;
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

/** The folder the panel works on. */
export type PanelFolder = {
  root?: string;
  /** Picked in the panel, not the open project. */
  chosen: boolean;
  /** A project is open, so the panel can go back to it. */
  hasProject: boolean;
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
  rows: Rows;
  categories: PanelCategory[];
  keywords: string;
  filename: string;
  paths: string;
  forceBundle: boolean;
  forceIgnored: boolean;
  ignoredPaths: string;
  version: string;
  singleFile: boolean;
  excludePaths: string;
  excludeFormats: string;
  extraFormats: string;
  lastExportDir?: string;
  lastPromptPath?: string;
  manifestPath?: string;
  status: string;
  folder: PanelFolder;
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
  session: WorkspaceSession | undefined,
  settings: PanelSettings,
  catalogStatus: PanelSnapshot["catalogStatus"] = "loading",
  folder: PanelFolder = { root: session?.root, chosen: false, hasProject: true },
): PanelSnapshot {
  const counts = session?.counts;
  const visible = counts?.visible ?? 0;
  const checked = counts?.checked ?? 0;
  const transport = settings.transport || "tar-gz";
  const transportLabel = transport === "tar-gz" ? "gzip" : "text";
  return {
    catalogStatus,
    catalogReady: counts !== undefined,
    exporting: session?.exporting === true,
    searchQuery: session?.search ?? "",
    formatFilter: session?.format ?? "",
    formats: counts?.formats ?? [],
    resultCount: visible,
    selectedCount: checked,
    oversizedCount: counts?.oversized ?? 0,
    pathsNote: unmatchedPathsNote(counts?.missingPaths ?? [], settings.forceIgnored),
    transport,
    task: settings.task,
    transportLabel,
    selectAllChecked: visible > 0 && checked === visible,
    selectAllMixed: checked > 0 && checked < visible,
    rows: session?.rows ?? { offset: 0, total: 0, rows: [] },
    categories: (counts?.categories ?? []).map(({ name, count }) => ({
      id: name,
      label: name.replaceAll("_", " "),
      count,
      checked: session?.categoryChecked(name) ?? true,
    })),
    keywords: session?.filters.keywords ?? "",
    filename: session?.filters.filename ?? "",
    paths: session?.filters.paths ?? "",
    forceBundle: settings.forceBundle,
    forceIgnored: settings.forceIgnored,
    ignoredPaths: settings.forceIgnoredPaths,
    version: settings.version ?? "",
    singleFile: settings.singleFile,
    excludePaths: settings.excludePaths,
    excludeFormats: settings.excludeFormats ?? "",
    extraFormats: settings.forceIncludeFormats,
    lastExportDir: session?.lastExport?.outputDir,
    lastPromptPath: session?.lastExport?.promptPath,
    manifestPath: session?.lastExport?.manifestPath,
    status: counts
      ? `${visible} results · ${checked} selected · ${transportLabel}`
      : { loading: "Cataloging this folder…", retry: "Catalog unavailable", noFolder: "No folder open" }[catalogStatus],
    folder,
  };
}

/** Deeper folders share the last indent, so a very deep tree still fits the panel. */
const MAX_INDENT = 12;

/** The loaded rows of the file tree. The panel script adds the space of the rows that are not loaded. */
export function rowsMarkup(rows: Rows): string {
  return rows.rows
    .map((row) => {
      const indent = `indent-${Math.min(row.depth, MAX_INDENT)}`;
      const path = attr(row.relPath);
      if (row.folder) {
        return `<button type="button" class="row folder ${indent}" data-folder="${path}" aria-expanded="${row.open}" title="${path}"><span aria-hidden="true">${row.open ? "▾" : "▸"}</span> <span class="file-name">${escapeHtml(row.name)}</span></button>`;
      }
      const large = row.oversized ? ` <span class="warning">large</span>` : "";
      return `<label class="row file ${indent}"><input type="checkbox" data-path="${path}" ${row.checked ? "checked" : ""}/> <span class="file-name" title="${path}">${escapeHtml(row.name)}</span>${large}</label>`;
    })
    .join("");
}

/** The working folder, a button to choose another and, after that, one to go back. */
function folderMarkup({ root, chosen, hasProject }: PanelFolder): string {
  const name = root ? root.split(/[\\/]/).filter(Boolean).pop() ?? root : "No folder";
  const back = chosen && hasProject
    ? `<button type="button" class="link" data-action="useProject">Back to current project</button>`
    : "";
  const title = root ? `Working folder: ${root}` : "No working folder";
  return `<div class="folder-bar" data-section="folder"><span class="folder-name" title="${attr(title)}"><strong>${escapeHtml(name)}</strong>${chosen ? ` <span class="hint">${escapeHtml(root ?? "")}</span>` : ""}</span><button type="button" class="choose-folder" data-action="chooseFolder" title="Choose another folder" aria-label="Choose another folder">…</button>${back}</div>`;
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
    ? `<button type="button" class="link" data-action="openFolder">Reveal output</button> <button type="button" class="link" data-action="openManifest">Manifest</button> <button type="button" class="link" data-action="openPrompt">Open prompt</button><div class="hint output-path">Output: ${escapeHtml(snapshot.lastExportDir)}</div>`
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
${folderMarkup(snapshot.folder)}
<section data-section="search"><input id="search" type="search" aria-label="Search files" placeholder="Search files…" value="${attr(snapshot.searchQuery)}" /></section>
<section data-section="format" class="option"><label for="format">File format</label><select id="format">${formats}</select></section>
<section data-section="meta" class="meta" role="status">${escapeHtml(snapshot.status)}${oversized}${pathsNote}</section>
<section data-section="export"><button type="button" class="primary" id="export" ${snapshot.exporting || !canExport ? "disabled" : ""}>${snapshot.exporting ? "Exporting…" : snapshot.catalogReady ? `Export ${snapshot.selectedCount} ${snapshot.selectedCount === 1 ? "file" : "files"}` : canExport ? "Export when ready" : "Export"}</button></section>
<section data-section="selectAll" class="actions"><label><input type="checkbox" id="selectAll" ${snapshot.selectAllChecked ? "checked" : ""} ${snapshot.selectAllMixed ? "data-mixed" : ""} ${snapshot.resultCount === 0 ? "disabled" : ""}/> Select all results</label>${filtering ? `<button type="button" class="link" data-action="clearSearch">Clear filters</button>` : ""}</section>
<details data-section="files" id="files" open><summary>Files</summary><div class="tree" id="tree" data-offset="${snapshot.rows.offset}" data-total="${snapshot.rows.total}">${snapshot.rows.total ? `<div id="rows">${rowsMarkup(snapshot.rows)}</div>` : `<div class="hint">${empty}</div>${openFolder}`}</div></details>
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
    <label class="chip"><input type="checkbox" id="singleFile" ${snapshot.singleFile ? "checked" : ""}/> Single file (no split)</label>
    <input id="excludePaths" aria-label="Exclude paths" placeholder="Exclude paths" value="${attr(snapshot.excludePaths)}" />
    <input id="excludeFormats" aria-label="Exclude formats" placeholder="Exclude formats (.pdf, .md)" value="${attr(snapshot.excludeFormats)}" />
    <input id="extraFormats" aria-label="Extra formats" placeholder="Extra formats (.sqlite3)" value="${attr(snapshot.extraFormats)}" />
  </details>
</details>
<section data-section="lastExport" class="actions"${last ? "" : " hidden"}>${last}</section>
<footer data-section="version" class="meta version">Build AI Context v${escapeHtml(snapshot.version)}</footer>
`.trim();
}
