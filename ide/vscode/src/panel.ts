import * as vscode from "vscode";
import type { Rows } from "../../protocol/generated/protocol.ts";
import { panelMarkup, rowsMarkup, type PanelSnapshot } from "./panelModel.ts";

export type PanelMessage =
  | { type: "search"; value: string }
  | { type: "format"; value: string }
  | { type: "selectAll"; checked: boolean }
  | { type: "toggleFile"; path: string; checked: boolean }
  | { type: "toggleCategory"; category: string }
  | { type: "toggleFolder"; path: string }
  | { type: "rows"; offset: number }
  | { type: "export" }
  | { type: "restore" }
  | { type: "refresh" }
  | { type: "clearSearch" }
  | { type: "openWorkspace" }
  | { type: "chooseFolder" }
  | { type: "useProject" }
  | { type: "transport"; value: string }
  | { type: "keywords"; value: string }
  | { type: "paths" | "task" | "filename"; value: string }
  | { type: "setting"; key: "forceBundle" | "forceIgnored" | "singleFile"; checked: boolean }
  | { type: "ignoredPaths"; value: string }
  | { type: "excludePaths"; value: string }
  | { type: "excludeFormats"; value: string }
  | { type: "extraFormats"; value: string }
  | { type: "openFolder" }
  | { type: "openManifest" }
  | { type: "openPrompt" };

export class BaicPanelView implements vscode.WebviewViewProvider {
  static readonly viewId = "baic.panel";
  private view?: vscode.WebviewView;

  constructor(
    private readonly getSnapshot: () => PanelSnapshot,
    private readonly onMessage: (message: PanelMessage) => void,
  ) {}

  resolveWebviewView(webviewView: vscode.WebviewView): void {
    this.view = webviewView;
    webviewView.webview.options = { enableScripts: true };
    webviewView.webview.onDidReceiveMessage((message: PanelMessage) => this.onMessage(message));
    this.refresh(true);
  }

  refresh(full = false): void {
    if (!this.view) return;
    const snapshot = this.getSnapshot();
    if (full || !this.view.webview.html) {
      this.view.webview.html = renderPanelPage(this.view.webview, snapshot);
      return;
    }
    void this.view.webview.postMessage({ type: "snapshot", snapshot, markup: panelMarkup(snapshot) });
  }

  /** Replace only the file rows, so scrolling does not redraw the panel. */
  showRows(rows: Rows): void {
    void this.view?.webview.postMessage({ type: "rows", offset: rows.offset, total: rows.total, markup: rowsMarkup(rows) });
  }
}

function nonce(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

export function renderPanelPage(webview: vscode.Webview, snapshot: PanelSnapshot): string {
  const n = nonce();
  const csp = `default-src 'none'; img-src ${webview.cspSource} data:; style-src 'nonce-${n}'; script-src 'nonce-${n}';`;
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta http-equiv="Content-Security-Policy" content="${csp}"/>
<style nonce="${n}">
:root { color-scheme: light dark; }
html, body { margin: 0; padding: 0; height: 100%; }
body {
  font: 13px/1.4 var(--vscode-font-family);
  color: var(--vscode-foreground);
  background: var(--vscode-sideBar-background);
}
#root {
  min-height: 100%;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding: 10px 12px;
}
#root > * { flex: none; }
#root > details[data-section="files"] > .tree { max-height: 55vh; }
#root > details[data-section="files"]:not([open]) > .tree { display: none; }
#options[open] { max-height: 36vh; overflow: auto; }
[hidden] { display: none !important; }
summary { cursor: pointer; }
:focus-visible { outline: 1px solid var(--vscode-focusBorder); outline-offset: 2px; }
.meta { font-size: 12px; color: var(--vscode-descriptionForeground); margin: 0; }
.hint { color: var(--vscode-descriptionForeground); font-size: 12px; }
.primary {
  width: 100%;
  background: var(--vscode-button-background);
  color: var(--vscode-button-foreground);
  border: 0;
  border-radius: 4px;
  padding: 8px 12px;
  font-weight: 650;
  cursor: pointer;
}
.primary:disabled { opacity: .55; cursor: default; }
.primary:hover:not(:disabled) { background: var(--vscode-button-hoverBackground); }
.folder-bar { display: flex; align-items: flex-start; flex-wrap: wrap; gap: 4px 8px; }
.folder-name { flex: 1; min-width: 0; overflow-wrap: anywhere; }
.output-path { width: 100%; overflow-wrap: anywhere; }
.choose-folder {
  background: var(--vscode-button-secondaryBackground); color: var(--vscode-button-secondaryForeground);
  border: 1px solid var(--vscode-button-border, var(--vscode-widget-border, var(--vscode-descriptionForeground)));
  border-radius: 4px; padding: 2px 10px; font: inherit; cursor: pointer;
}
.folder-bar .link { flex-basis: 100%; text-align: left; }
.choose-folder:hover { background: var(--vscode-button-secondaryHoverBackground); }
.actions { display: flex; gap: 12px; margin: 0; align-items: center; flex-wrap: wrap; }
.link {
  background: none; border: 0; padding: 0; color: var(--vscode-textLink-foreground);
  cursor: pointer; font: inherit;
}
.label {
  font-size: 11px; text-transform: uppercase; letter-spacing: .08em;
  color: var(--vscode-descriptionForeground); border-top: 1px solid var(--vscode-widget-border);
  padding-top: 6px; margin: 0 0 4px;
}
.option { display: flex; justify-content: space-between; align-items: center; gap: 8px; margin: 0; }
.option.categories { align-items: flex-start; }
input[type="search"], input:not([type="checkbox"]), select {
  width: 100%; box-sizing: border-box;
  background: var(--vscode-input-background); color: var(--vscode-input-foreground);
  border: 1px solid var(--vscode-input-border, var(--vscode-widget-border));
  border-radius: 4px; padding: 6px 8px; font: inherit;
}
select { width: auto; min-width: 88px; max-width: 60%; }
.link:hover { text-decoration: underline; }
.file:focus-within, .folder:focus-visible { background: var(--vscode-list-hoverBackground); }
.tree { overflow: auto; }
.row { height: 22px; box-sizing: border-box; display: flex; gap: 6px; align-items: center; white-space: nowrap; }
.folder { width: 100%; background: none; border: 0; color: inherit; font: inherit; text-align: left; cursor: pointer; }
.folder:hover { background: var(--vscode-list-hoverBackground); }
${Array.from({ length: 13 }, (_, depth) => `.indent-${depth} { padding: 0 0 0 ${2 + depth * 12}px; }`).join("\n")}
.file-name { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.file input { flex: none; }
.file:hover { background: var(--vscode-list-hoverBackground); }
#options input:not([type="checkbox"]) { margin-top: 4px; }
.chip { display: flex; gap: 6px; align-items: center; white-space: nowrap; }
.warning { color: var(--vscode-editorWarning-foreground); }
.section { padding-top: 2px; }
.chips { display: flex; flex-wrap: wrap; gap: 6px 10px; justify-content: flex-end; }
.field-label { display: block; margin: 8px 0 4px; color: var(--vscode-descriptionForeground); }
.advanced { margin-top: 8px; color: var(--vscode-descriptionForeground); font-size: 12px; }
.advanced > * { margin: 6px 0; display: block; }
.version { margin-top: 12px; font-size: 11px; opacity: 0.8; }
</style>
</head>
<body>
<div id="root">${panelMarkup(snapshot)}</div>
<script nonce="${n}">
const vscode = acquireVsCodeApi();
const root = document.getElementById('root');
function send(msg) { vscode.postMessage(msg); }
const lastSent = {};
const ROW = 22;
const WINDOW = 200;
let asked = -1;
// Reserve the height of the rows that are not loaded, so the scrollbar covers the whole tree.
function placeRows() {
  const tree = document.getElementById('tree');
  const rows = document.getElementById('rows');
  if (!tree || !rows) return;
  const offset = Number(tree.dataset.offset);
  rows.style.paddingTop = offset * ROW + 'px';
  rows.style.paddingBottom = Math.max(0, Number(tree.dataset.total) - offset - rows.children.length) * ROW + 'px';
}
function askForRows() {
  const tree = document.getElementById('tree');
  const rows = document.getElementById('rows');
  if (!tree || !rows) return;
  const offset = Number(tree.dataset.offset);
  const total = Number(tree.dataset.total);
  const first = Math.min(total, Math.floor(tree.scrollTop / ROW));
  const last = Math.min(total, first + Math.ceil(tree.clientHeight / ROW) + 1);
  if (first >= offset && last <= offset + rows.children.length) return;
  const next = Math.max(0, first - Math.floor(WINDOW / 3));
  if (asked === next) return;
  asked = next;
  send({ type: 'rows', offset: next });
}
function bindRows() {
  placeRows();
  root.querySelectorAll('input[data-path]').forEach((el) => {
    el.addEventListener('change', (e) => send({ type: 'toggleFile', path: e.target.dataset.path, checked: e.target.checked }));
  });
  root.querySelectorAll('[data-folder]').forEach((el) => {
    el.addEventListener('click', (e) => send({ type: 'toggleFolder', path: e.currentTarget.dataset.folder }));
  });
}
let searchTimer;
function bind() {
  const search = document.getElementById('search');
  // Typing waits a moment, so a fast typist sends one search instead of one for each key.
  search?.addEventListener('input', (e) => {
    clearTimeout(searchTimer);
    const value = e.target.value;
    searchTimer = setTimeout(() => send({ type: 'search', value }), 75);
  });
  document.getElementById('tree')?.addEventListener('scroll', askForRows);
  document.getElementById('format')?.addEventListener('change', (e) => send({ type: 'format', value: e.target.value }));
  const selectAll = document.getElementById('selectAll');
  selectAll.indeterminate = selectAll.hasAttribute('data-mixed');
  selectAll.addEventListener('change', (e) => send({ type: 'selectAll', checked: e.target.checked }));
  document.getElementById('export')?.addEventListener('click', () => send({ type: 'export' }));
  document.getElementById('refresh')?.addEventListener('click', () => send({ type: 'refresh' }));
  document.getElementById('restore')?.addEventListener('click', () => send({ type: 'restore' }));
  document.getElementById('transport')?.addEventListener('change', (e) => send({ type: 'transport', value: e.target.value }));
  document.getElementById('keywords')?.addEventListener('change', (e) => send({ type: 'keywords', value: e.target.value }));
  // Text fields apply on Enter, on focus loss and shortly after a paste. A redraw replaces the
  // element and restores its text by script, after which the browser no longer fires 'change',
  // so compare against the last value sent instead of relying on 'change' alone.
  for (const field of ['paths', 'task', 'filename']) {
    const el = document.getElementById(field);
    if (!el) continue;
    if (lastSent[field] === undefined) lastSent[field] = el.value;
    const commit = () => {
      if (lastSent[field] === el.value) return;
      lastSent[field] = el.value;
      send({ type: field, value: el.value });
    };
    el.addEventListener('change', commit);
    el.addEventListener('blur', commit);
    el.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); commit(); } });
    el.addEventListener('paste', () => setTimeout(commit, 0));
  }
  document.getElementById('forceBundle')?.addEventListener('change', (e) => send({ type: 'setting', key: 'forceBundle', checked: e.target.checked }));
  document.getElementById('forceIgnored')?.addEventListener('change', (e) => send({ type: 'setting', key: 'forceIgnored', checked: e.target.checked }));
  document.getElementById('ignoredPaths')?.addEventListener('change', (e) => send({ type: 'ignoredPaths', value: e.target.value }));
  document.getElementById('singleFile')?.addEventListener('change', (e) => send({ type: 'setting', key: 'singleFile', checked: e.target.checked }));
  document.getElementById('excludePaths')?.addEventListener('change', (e) => send({ type: 'excludePaths', value: e.target.value }));
  document.getElementById('excludeFormats')?.addEventListener('change', (e) => send({ type: 'excludeFormats', value: e.target.value }));
  document.getElementById('extraFormats')?.addEventListener('change', (e) => send({ type: 'extraFormats', value: e.target.value }));
  bindRows();
  root.querySelectorAll('input[data-category]').forEach((el) => {
    el.addEventListener('change', (e) => send({ type: 'toggleCategory', category: e.target.dataset.category }));
  });
  root.querySelectorAll('[data-action]').forEach((el) => {
    el.addEventListener('click', (e) => send({ type: e.currentTarget.dataset.action }));
  });
}
bind();
let filterKey = JSON.stringify([document.getElementById('search').value, document.getElementById('format').value]);
// Pressing a button first takes focus from a text field. The field then applies its text and the
// host answers with a redraw, which would replace the button before the release and lose the click.
// So while the mouse is down, keep the newest snapshot and draw it once the click has fired.
let pressed = false;
let held = null;
function release() {
  setTimeout(() => {
    pressed = false;
    if (held) { const data = held; held = null; draw(data); }
  }, 0);
}
window.addEventListener('pointerdown', (e) => { pressed = e.button === 0; }, true);
for (const end of ['pointerup', 'pointercancel', 'contextmenu', 'blur']) window.addEventListener(end, (e) => {
  if (end !== 'blur' || !e.target || e.target === window) release(); // not a field's own blur
}, true);
window.addEventListener('message', (event) => {
  const data = event.data;
  if (data?.type === 'rows') {
    asked = -1;
    const tree = document.getElementById('tree');
    const rows = document.getElementById('rows');
    if (!tree || !rows) return;
    const focused = document.activeElement;
    const path = rows.contains(focused) ? focused.dataset.path ?? focused.dataset.folder : undefined;
    const top = tree.scrollTop;
    tree.dataset.offset = data.offset;
    tree.dataset.total = data.total;
    rows.innerHTML = data.markup;
    bindRows();
    tree.scrollTop = top;
    if (path !== undefined) {
      rows.querySelector('[data-path="' + CSS.escape(path) + '"], [data-folder="' + CSS.escape(path) + '"]')?.focus({ preventScroll: true });
    }
    askForRows();
    return;
  }
  if (data?.type !== 'snapshot') return;
  if (pressed) held = data; else draw(data);
});
function draw(data) {
  asked = -1;
  const active = document.activeElement;
  const keep = active && ['search', 'keywords', 'paths', 'task', 'filename', 'excludePaths', 'excludeFormats', 'extraFormats'].includes(active.id) ? { id: active.id, start: active.selectionStart, end: active.selectionEnd, value: active.value } : null;
  const activePath = active?.dataset.path;
  const activeFolder = active?.dataset.folder;
  const activeAction = active?.dataset.action;
  const activeId = active?.id;
  const nextFilterKey = JSON.stringify([data.snapshot.searchQuery, data.snapshot.formatFilter]);
  const filterChanged = filterKey !== nextFilterKey;
  filterKey = nextFilterKey;
  const scroll = root.querySelector('.tree')?.scrollTop ?? 0;
  const optionsScroll = document.getElementById('options')?.scrollTop ?? 0;
  const disclosures = new Map(Array.from(root.querySelectorAll('details'), (el) => [el.id, el.open]));
  root.innerHTML = data.markup;
  for (const el of root.querySelectorAll('details')) {
    if (disclosures.has(el.id)) el.open = disclosures.get(el.id);
  }
  bind();
  root.querySelector('.tree').scrollTop = filterChanged ? 0 : scroll;
  document.getElementById('options').scrollTop = optionsScroll;
  if (!keep && activePath) {
    root.querySelector('input[data-path="' + CSS.escape(activePath) + '"]')?.focus({ preventScroll: true });
  } else if (activeFolder) {
    root.querySelector('[data-folder="' + CSS.escape(activeFolder) + '"]')?.focus({ preventScroll: true });
  } else if (activeAction) {
    const action = root.querySelector('[data-action="' + CSS.escape(activeAction) + '"]');
    (action ?? (activeAction === 'clearSearch' ? document.getElementById('search') : null))?.focus({ preventScroll: true });
  } else if (!keep && activeId) {
    document.getElementById(activeId)?.focus({ preventScroll: true });
  }
  if (keep) {
    const el = document.getElementById(keep.id);
    if (el) { el.value = keep.value; el.focus(); try { el.setSelectionRange(keep.start, keep.end); } catch (_) {} }
  }
  askForRows();
}
</script>
</body>
</html>`;
}
