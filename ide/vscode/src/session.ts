import type {
  ArtifactParams,
  ArtifactResult,
  ExportParams,
  ExportResult,
  FilterParams,
  OpenParams,
  RestoreResult,
  Rows,
  SessionCounts,
} from "../../protocol/generated/protocol.ts";
import { isAbsolute, relative, sep } from "node:path";
import { EngineError, EngineStopped, NO_SESSION, type Engine, type RequestOptions } from "./engine.ts";

/** Rows the panel holds at once; the engine returns at most this many. */
export const ROW_WINDOW = 200;

export type Filters = Omit<FilterParams, "root">;
/** `file` relative to `root` with "/" separators, or undefined when it is outside. */
export function pathInside(root: string, file: string): string | undefined {
  const path = relative(root, file);
  if (path === ".." || path.startsWith(`..${sep}`) || isAbsolute(path)) return undefined;
  return path.split(sep).join("/") || ".";
}

/** Settings for a standalone file tree or code graph. */
export type ArtifactOptions = Pick<ArtifactParams, "noSplit" | "updateGitignore">;
export type ScanOptions = Omit<OpenParams, "root" | "keepSelection">;

export function emptyFilters(maxFileLines = 3000): Filters {
  return { categories: [], categoriesConstrained: false, paths: "", filename: "", keywords: "", maxFileLines };
}

function lostSession(error: unknown): boolean {
  return error instanceof EngineStopped || (error instanceof EngineError && error.code === NO_SESSION);
}

/**
 * The panel's link to the engine. The engine holds the catalog and which files are checked; this keeps what the
 * user typed, so a restarted engine can be brought back to the same filters.
 */
export class WorkspaceSession {
  counts?: SessionCounts;
  rows: Rows = { offset: 0, total: 0, rows: [] };
  filters: Filters;
  search = "";
  format = "";
  exporting = false;
  lastExport?: ExportResult;
  /** Folders the user opened or closed since the search or format last changed. */
  private toggled = new Set<string>();
  private rowOffset = 0;
  private options?: ScanOptions;
  private restarted = false;
  /** Counts the scans, so an older one that ends late cannot replace the newest. */
  private scans = 0;

  constructor(private readonly engine: Engine, readonly root: string, maxFileLines?: number) {
    this.filters = emptyFilters(maxFileLines);
  }

  /** Scan the folder. `keepChecks` keeps ticked and unticked files, for options that do not change the list. */
  async open(options: ScanOptions, keepChecks = false, request: RequestOptions = {}): Promise<void> {
    const scan = ++this.scans;
    this.restarted = false;
    const keepSelection = keepChecks && this.counts !== undefined;
    let counts = await this.recovering(() => this.openEngine(options, keepSelection, request));
    if (scan !== this.scans) return;
    if (!keepSelection || this.restarted) counts = await this.restore();
    if (scan !== this.scans) return;
    this.options = options;
    this.counts = counts;
    await this.loadRows();
  }

  async applyFilters(change: Partial<Filters>): Promise<void> {
    const previous = this.filters;
    this.filters = { ...this.filters, ...change };
    if (!this.counts) return;
    try {
      await this.update("session/setFilters", this.filters);
    } catch (error) {
      if (!lostSession(error)) this.filters = previous;
      throw error;
    }
  }

  async setSearch(text: string): Promise<void> {
    this.search = text;
    this.resetTree();
    await this.update("session/setSearch", { text });
  }

  async setFormat(format: string): Promise<void> {
    this.format = format;
    this.resetTree();
    await this.update("session/setFormat", { format });
  }

  async toggleFile(relPath: string, checked: boolean): Promise<void> {
    await this.update("session/toggleFile", { relPath, checked });
  }

  async setVisibleChecked(checked: boolean): Promise<void> {
    await this.update("session/setVisibleChecked", { checked });
  }

  async toggleCategory(category: string): Promise<void> {
    if (!this.counts) return;
    const current = this.filters.categoriesConstrained
      ? this.filters.categories
      : this.counts.categories.map((item) => item.name);
    const categories = current.includes(category)
      ? current.filter((name) => name !== category)
      : [...current, category];
    await this.applyFilters({ categories, categoriesConstrained: true });
  }

  categoryChecked(category: string): boolean {
    return !this.filters.categoriesConstrained || this.filters.categories.includes(category);
  }

  async addPath(relPath: string): Promise<void> {
    const paths = this.filters.paths.split(/[,;\n]+/).map((path) => path.trim()).filter(Boolean);
    if (!paths.includes(relPath)) await this.applyFilters({ paths: [...paths, relPath].join(", ") });
  }

  async toggleFolder(relPath: string): Promise<void> {
    if (!this.toggled.delete(relPath)) this.toggled.add(relPath);
    await this.loadRows();
  }

  /** Load the rows around the one the user scrolled to. */
  async showRows(offset: number): Promise<void> {
    this.rowOffset = Math.max(0, Math.floor(offset));
    await this.loadRows();
  }

  async export(params: Omit<ExportParams, "root">, request: RequestOptions = {}): Promise<ExportResult> {
    const result = await this.call<ExportResult>("session/export", params, request);
    this.lastExport = result;
    return result;
  }

  writeTree(options: ArtifactOptions): Promise<ArtifactResult> {
    return this.call("session/writeTree", { format: "txt", ...options });
  }

  writeGraph(format: string, options: ArtifactOptions): Promise<ArtifactResult> {
    return this.call("session/writeGraph", { format, ...options });
  }

  private resetTree(): void {
    this.toggled.clear();
    this.rowOffset = 0;
  }

  private async update(method: string, params: object): Promise<void> {
    if (!this.counts) return;
    this.counts = await this.call<SessionCounts>(method, params);
    await this.loadRows();
  }

  private async loadRows(): Promise<void> {
    if (!this.counts) return;
    const load = () =>
      this.call<Rows>("session/rows", { offset: this.rowOffset, limit: ROW_WINDOW, toggled: [...this.toggled] });
    let rows = await load();
    if (!rows.rows.length && rows.total) {
      this.rowOffset = Math.max(0, rows.total - ROW_WINDOW);
      rows = await load();
    }
    this.rows = rows;
  }

  private openEngine(options: ScanOptions, keepSelection: boolean, request: RequestOptions): Promise<SessionCounts> {
    return this.engine.request("session/open", { root: this.root, ...options, keepSelection }, request);
  }

  /** Give a new engine session the filters, the search and the format. */
  private async restore(): Promise<SessionCounts> {
    const send = (method: string, params: object) =>
      this.engine.request<SessionCounts>(method, { root: this.root, ...params });
    await send("session/setFilters", this.filters);
    await send("session/setSearch", { text: this.search });
    return send("session/setFormat", { format: this.format });
  }

  private call<T>(method: string, params: object, request: RequestOptions = {}): Promise<T> {
    return this.recovering(() => this.engine.request<T>(method, { root: this.root, ...params }, request), async () => {
      if (!this.options) return;
      await this.openEngine(this.options, false, {});
      this.counts = await this.restore();
    });
  }

  /** Run a request again once after the engine lost the session; a second loss before the next scan is an error. */
  private async recovering<T>(run: () => Promise<T>, reopen?: () => Promise<void>): Promise<T> {
    try {
      return await run();
    } catch (error) {
      if (!lostSession(error) || this.restarted) throw error;
      this.restarted = true;
      await reopen?.();
      return run();
    }
  }
}

export function restoreExport(engine: Engine, path: string, dest: string, force: boolean): Promise<RestoreResult> {
  return engine.request("restore", { path, dest, force });
}

/** One line for the panel when Paths entries match no file, or "" when every entry matched. */
export function unmatchedPathsNote(missing: string[], forceIgnored: boolean): string {
  if (!missing.length) return "";
  const head = `${missing.length} ${missing.length === 1 ? "path" : "paths"} matched no files: ${missing.join(", ")}.`;
  return forceIgnored
    ? `${head} Check that each path exists inside this workspace.`
    : `${head} Git-ignored folders need Include ignored paths.`;
}
