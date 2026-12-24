import { findLegacyExtension, legacyConflictMessage } from "./legacy";
import * as vscode from "vscode";
import type { ArtifactResult, ExportResult } from "../../protocol/generated/protocol.ts";
import { Engine, EngineError, REQUEST_CANCELED } from "./engine.ts";
import { installEngine } from "./engineBinary.ts";
import { emptyFilters, pathInside, restoreExport, WorkspaceSession, type ArtifactOptions, type Filters, type ScanOptions } from "./session.ts";
import { denyUntrustedWrite } from "./trust.ts";
import { BaicPanelView, type PanelMessage } from "./panel.ts";
import { panelSnapshot } from "./panelModel.ts";

function cfg() {
  return vscode.workspace.getConfiguration("baic");
}

export function activate(context: vscode.ExtensionContext): void {
  const legacy = findLegacyExtension((id) => vscode.extensions.getExtension(id) !== undefined);
  if (legacy) {
    void vscode.window.showErrorMessage(legacyConflictMessage(legacy), "Uninstall").then(async (choice) => {
      if (choice !== "Uninstall") return;
      await vscode.commands.executeCommand("workbench.extensions.uninstallExtension", legacy);
      await vscode.commands.executeCommand("workbench.action.reloadWindow");
    });
    return;
  }
  const extensionVersion = String(context.extension.packageJSON.version ?? "");
  const log = vscode.window.createOutputChannel("Build AI Context");
  const engine = new Engine({
    binary: () => installEngine(context.extensionPath, context.globalStorageUri.fsPath, extensionVersion),
    client: `vscode ${extensionVersion}`,
    log: (line) => log.appendLine(line),
  });
  const projectRoot = () => vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
  /** A folder picked in the panel. It is not saved, so every launch starts on the open project. */
  let chosenRoot: string | undefined;
  /** The folder the panel works on: search, export, file tree, code graph and their output. */
  const workspaceRoot = () => chosenRoot ?? projectRoot();
  /** Settings go to the open project, or to the user when no folder is open. */
  const configTarget = () =>
    projectRoot() ? vscode.ConfigurationTarget.Workspace : vscode.ConfigurationTarget.Global;
  let current: WorkspaceSession | undefined;
  /** The session of the working folder. */
  const session = (): WorkspaceSession | undefined => {
    const root = workspaceRoot();
    if (current?.root !== root) current = root ? new WorkspaceSession(engine, root, largeFileLimit()) : undefined;
    return current;
  };
  const largeFileLimit = () =>
    (cfg().get<boolean>("forceBundle") ?? false) ? 0 : (cfg().get<number>("maxFileLines") ?? 3000);
  const panelSettings = () => ({
    version: extensionVersion,
    task: cfg().get<string>("task") ?? "",
    transport: cfg().get<string>("transport") ?? "tar-gz",
    forceBundle: cfg().get<boolean>("forceBundle") ?? false,
    forceIgnored: cfg().get<boolean>("forceIgnored") ?? false,
    forceIgnoredPaths: cfg().get<string>("forceIgnoredPaths") ?? "",
    singleFile: cfg().get<boolean>("singleFile") ?? false,
    excludePaths: cfg().get<string>("excludePaths") ?? "",
    excludeFormats: cfg().get<string>("excludeFormats") ?? "",
    forceIncludeFormats: cfg().get<string>("forceIncludeFormats") ?? "",
  });
  let activeScans = 0;
  let attemptedScan = false;
  const snapshot = () => panelSnapshot(
    session(),
    panelSettings(),
    !workspaceRoot() ? "noFolder" : activeScans || !attemptedScan ? "loading" : "retry",
    { root: workspaceRoot(), chosen: chosenRoot !== undefined, hasProject: projectRoot() !== undefined },
  );
  let panelView: BaicPanelView;
  const refreshAll = () => panelView?.refresh();

  const report = (error: unknown) => {
    refreshAll();
    if (error instanceof EngineError && error.code === REQUEST_CANCELED) return;
    void vscode.window.showErrorMessage(error instanceof Error ? error.message : String(error));
  };
  /** Redraw when a change to the selection is done. */
  const then = (change: Promise<unknown> | undefined) => void change?.then(refreshAll, report);
  const filter = (change: Partial<Filters>) => then(session()?.applyFilters(change));

  const requireTrusted = (): boolean => {
    const message = denyUntrustedWrite(vscode.workspace.isTrusted);
    if (message) {
      vscode.window.showWarningMessage(message);
      return false;
    }
    return true;
  };

  const csv = (raw: string | undefined) =>
    (raw ?? "")
      .split(/[,;\s]+/)
      .map((t) => t.trim())
      .filter(Boolean);

  const scanOptions = (): ScanOptions => ({
    includeSecretFiles: cfg().get<boolean>("includeSecretFiles") ?? false,
    forcedPaths: (cfg().get<boolean>("forceIgnored") ?? false)
      ? [cfg().get<string>("forceIgnoredPaths") ?? "", session()?.filters.paths ?? ""].join("\n")
      : "",
    forceIncludeFormats: csv(cfg().get<string>("forceIncludeFormats")),
    excludeFormats: cfg().get<string>("excludeFormats") ?? "",
    excludePaths: cfg().get<string>("excludePaths") ?? "",
    transport: cfg().get<string>("transport") ?? "tar-gz",
  });

  // Each option change starts a scan and stops the one before it.
  let activeScan: vscode.CancellationTokenSource | undefined;
  const applyPaths = (paths: string) => {
    if (cfg().get<boolean>("forceIgnored") ?? false) {
      const target = session();
      if (target) target.filters = { ...target.filters, paths };
      void scanCmd(true);
    } else filter({ paths });
  };
  const scanCmd = async (quiet = false, keepChecks = false) => {
    if (!requireTrusted()) return;
    const target = session();
    if (!target) {
      if (!quiet) vscode.window.showWarningMessage("Open or choose a folder first.");
      return;
    }
    target.filters.maxFileLines = largeFileLimit();
    activeScan?.cancel();
    const source = (activeScan = new vscode.CancellationTokenSource());
    activeScans++;
    attemptedScan = true;
    refreshAll();
    try {
      await vscode.window.withProgress(
        {
          location: quiet ? vscode.ProgressLocation.Window : vscode.ProgressLocation.Notification,
          title: "Cataloging workspace",
          cancellable: true,
        },
        async (_progress, token) => {
          token.onCancellationRequested(() => source.cancel());
          await target.open(scanOptions(), keepChecks, { cancel: source.token });
        },
      );
    } catch (error) {
      report(error);
    } finally {
      activeScans--;
      source.dispose();
      if (activeScan === source) activeScan = undefined;
      refreshAll();
    }
  };

  /** Work on another folder; undefined goes back to the open project. */
  const useFolder = async (folder: string | undefined) => {
    if (current?.exporting) {
      void vscode.window.showWarningMessage("Wait for the export to finish before you change the folder.");
      return;
    }
    const next = folder === projectRoot() ? undefined : folder;
    if (next === chosenRoot) return;
    activeScan?.cancel();
    chosenRoot = next;
    if (workspaceRoot()) await scanCmd(true);
    else refreshAll();
  };
  const chooseFolder = async () => {
    const root = workspaceRoot();
    const picked = await vscode.window.showOpenDialog({
      canSelectFolders: true,
      canSelectFiles: false,
      openLabel: "Use this folder",
      title: "Choose the folder to work on",
      defaultUri: root ? vscode.Uri.file(root) : undefined,
    });
    if (picked?.[0]) await useFolder(picked[0].fsPath);
  };
  /** Add an open file or Explorer item to Paths, when it is inside the working folder. */
  const addPath = (uri: vscode.Uri | undefined) => {
    const root = workspaceRoot();
    if (!root || !uri || uri.scheme !== "file") return;
    const path = pathInside(root, uri.fsPath);
    if (path === undefined) {
      void vscode.window.showWarningMessage(`${uri.fsPath} is outside the working folder ${root}.`);
      return;
    }
    then(session()?.addPath(path));
  };

  const runExport = async () => {
    if (!requireTrusted()) return;
    const target = session();
    if (!target) {
      vscode.window.showWarningMessage("Open or choose a folder first.");
      return;
    }
    if (!target.counts) await scanCmd(true);
    if (!target.counts) {
      vscode.window.showWarningMessage("No catalog for this folder.");
      return;
    }
    let includeSecretFiles = cfg().get<boolean>("includeSecretFiles") ?? false;
    if (includeSecretFiles) {
      const ok = await vscode.window.showWarningMessage(
        "Include secret-like files in this export?",
        { modal: true },
        "Include",
      );
      if (ok !== "Include") includeSecretFiles = false;
    }
    if (!target.counts.checked) {
      vscode.window.showWarningMessage("No files selected.");
      return;
    }
    const writeGraph = cfg().get<string>("writeGraph") ?? "off";
    const transport = cfg().get<string>("transport") ?? "tar-gz";
    if (transport !== "tar-gz" && csv(cfg().get<string>("forceIncludeFormats")).length) {
      vscode.window.showWarningMessage("Force include formats requires gzip transport.");
      return;
    }
    if (transport === "tar-gz" && (cfg().get<boolean>("redact") ?? false)) {
      vscode.window.showWarningMessage("Redact requires text transport.");
      return;
    }
    await vscode.window.withProgress(
      { location: vscode.ProgressLocation.Notification, title: "Exporting AI context", cancellable: true },
      async (progress, token) => {
        const result = await target.export(
          {
            outputDir: cfg().get<string>("outputDir") ?? "",
            transport,
            noSplit: cfg().get<boolean>("singleFile") ?? false,
            redact: cfg().get<boolean>("redact") ?? false,
            forceBundle: cfg().get<boolean>("forceBundle") ?? false,
            binaryPolicy: cfg().get<string>("binaryPolicy") ?? "include",
            task: cfg().get<string>("task") ?? "",
            projectOverview: cfg().get<boolean>("projectOverview") ?? false,
            graph: writeGraph === "off" ? "" : writeGraph,
            includeSecretFiles,
            updateGitignore: cfg().get<boolean>("updateGitignore") ?? true,
          },
          { cancel: token, onProgress: (message) => progress.report({ message }) },
        );
        refreshAll();
        void announceExport(result);
      },
    );
  };

  const announceExport = async (result: ExportResult) => {
    const parts = result.autoSplitParts > 1 ? `, in ${result.autoSplitParts} parts because it is over 19.9 MB` : "";
    if (result.oversized.length) void vscode.window.showWarningMessage(result.oversized.join(" "));
    const pick = await vscode.window.showInformationMessage(
      `Exported ${result.filesExported} files to ${result.outputDir}${parts}`,
      "Open folder",
      "Open Agent Contract",
      "Copy path",
    );
    if (pick === "Open folder") {
      await vscode.commands.executeCommand("revealFileInOS", vscode.Uri.file(result.outputDir));
    } else if (pick === "Open Agent Contract") {
      const doc = await vscode.workspace.openTextDocument(result.promptPath);
      await vscode.window.showTextDocument(doc);
    } else if (pick === "Copy path") {
      await vscode.env.clipboard.writeText(result.outputDir);
    }
  };

  const exportCmd = async () => {
    const target = session();
    if (target?.exporting) return;
    if (target) target.exporting = true;
    refreshAll();
    try {
      await runExport();
    } catch (error) {
      report(error);
    } finally {
      if (target) target.exporting = false;
      refreshAll();
    }
  };

  const toggleSetting = async (key: string) => {
    const current = cfg().get<boolean>(key) ?? false;
    await cfg().update(key, !current, configTarget());
    refreshAll();
  };

  const handlePanelMessage = (message: PanelMessage) => {
    switch (message.type) {
      case "search":
        then(session()?.setSearch(message.value));
        return;
      case "clearSearch":
        void session()?.setSearch("").catch(report);
        then(session()?.setFormat(""));
        break;
      case "chooseFolder":
        void chooseFolder();
        return;
      case "useProject":
        void useFolder(undefined);
        return;
      case "openWorkspace":
        void vscode.commands.executeCommand("vscode.openFolder");
        break;
      case "format":
        then(session()?.setFormat(message.value));
        return;
      case "selectAll":
        then(session()?.setVisibleChecked(message.checked));
        return;
      case "toggleFile":
        then(session()?.toggleFile(message.path, message.checked));
        return;
      case "toggleFolder":
        then(session()?.toggleFolder(message.path));
        return;
      case "rows": {
        const target = session();
        void target?.showRows(message.offset).then(() => panelView.showRows(target.rows), report);
        return;
      }
      case "toggleCategory":
        then(session()?.toggleCategory(message.category));
        return;
      case "export":
        void exportCmd();
        return;
      case "restore":
        void vscode.commands.executeCommand("baic.restore");
        return;
      case "refresh":
        void scanCmd(false);
        return;
      case "transport":
        void cfg().update("transport", message.value, configTarget()).then(() => scanCmd(true, true));
        return;
      case "keywords":
        filter({ keywords: message.value });
        return;
      case "task":
        void cfg().update("task", message.value, configTarget()).then(refreshAll);
        return;
      case "filename":
        filter({ filename: message.value });
        return;
      case "paths":
        applyPaths(message.value);
        return;
      case "ignoredPaths":
        void cfg().update("forceIgnoredPaths", message.value, configTarget()).then(() => {
          if (cfg().get<boolean>("forceIgnored") ?? false) void scanCmd(true);
          else refreshAll();
        });
        return;
      case "setting":
        void cfg().update(message.key, message.checked, configTarget()).then(async () => {
          if (message.key === "forceIgnored") await scanCmd(true);
          else {
            if (message.key === "forceBundle") filter({ maxFileLines: largeFileLimit() });
            refreshAll();
          }
        });
        return;
      case "excludePaths":
        void cfg().update("excludePaths", message.value, configTarget()).then(() => scanCmd(true));
        return;
      case "excludeFormats":
        void cfg().update("excludeFormats", message.value, configTarget()).then(() => scanCmd(true));
        return;
      case "extraFormats":
        void cfg().update("forceIncludeFormats", message.value, configTarget()).then(() => scanCmd(true));
        return;
      case "openFolder":
        void vscode.commands.executeCommand("baic.openLastExport");
        return;
      case "openManifest":
        if (current?.lastExport) {
          void vscode.commands.executeCommand("vscode.open", vscode.Uri.file(current.lastExport.manifestPath));
        }
        return;
      case "openPrompt":
        void vscode.commands.executeCommand("baic.openAgentContract");
        return;
    }
  };

  const writeArtifact = async (
    label: string,
    write: (target: WorkspaceSession, options: ArtifactOptions) => Promise<ArtifactResult>,
  ) => {
    if (!requireTrusted()) return;
    const target = session();
    if (target && !target.counts) await scanCmd();
    if (!target?.counts) return;
    try {
      const { paths, promptPath, oversized } = await write(target, {
        noSplit: cfg().get<boolean>("singleFile") ?? false,
        updateGitignore: cfg().get<boolean>("updateGitignore") ?? true,
      });
      if (oversized.length) void vscode.window.showWarningMessage(oversized.join(" "));
      const parts = paths.length > 1 ? ` in ${paths.length} parts, with a prompt that explains them` : "";
      const actions = promptPath ? ["Open folder", "Open prompt"] : ["Open folder"];
      void vscode.window.showInformationMessage(`${label} written${parts}: ${paths[0]}`, ...actions).then(async (pick) => {
        if (pick === "Open folder") await vscode.commands.executeCommand("revealFileInOS", vscode.Uri.file(paths[0]));
        if (pick === "Open prompt") await vscode.window.showTextDocument(vscode.Uri.file(promptPath));
      });
    } catch (error) {
      report(error);
    }
  };

  panelView = new BaicPanelView(snapshot, handlePanelMessage);

  context.subscriptions.push(
    log,
    engine,
    vscode.window.registerWebviewViewProvider(BaicPanelView.viewId, panelView),
    vscode.commands.registerCommand("baic.scan", () => scanCmd(false)),
    vscode.commands.registerCommand("baic.export", exportCmd),
    vscode.commands.registerCommand("baic.searchFiles", async () => {
      const value = await vscode.window.showInputBox({
        prompt: "Search file names, paths, and categories",
        placeHolder: "Try .kt, README, or java_kotlin",
        value: session()?.search,
      });
      if (value === undefined) return;
      then(session()?.setSearch(value.trim()));
    }),
    vscode.commands.registerCommand("baic.chooseFormat", async () => {
      const picked = await vscode.window.showQuickPick(["All formats", ...(session()?.counts?.formats ?? [])], {
        placeHolder: "Filter the search results by file format",
      });
      if (!picked) return;
      then(session()?.setFormat(picked === "All formats" ? "" : picked));
    }),
    vscode.commands.registerCommand("baic.selectSearchResults", () => then(session()?.setVisibleChecked(true))),
    vscode.commands.registerCommand("baic.restore", async () => {
      if (!requireTrusted()) return;
      const picked = await vscode.window.showOpenDialog({
        canSelectFiles: false,
        canSelectFolders: true,
        canSelectMany: false,
        title: "Select a gzip export folder (manifest + payload)",
      });
      if (!picked?.[0]) return;
      const dest = await vscode.window.showOpenDialog({
        canSelectFiles: false,
        canSelectFolders: true,
        canSelectMany: false,
        title: "Select an empty folder to restore into",
      });
      if (!dest?.[0]) return;
      try {
        let result;
        try {
          result = await restoreExport(engine, picked[0].fsPath, dest[0].fsPath, false);
        } catch (err) {
          if (!(err instanceof EngineError) || !err.message.startsWith("Output is not empty")) throw err;
          const pick = await vscode.window.showWarningMessage(
            `${dest[0].fsPath} is not empty. Replace its contents with the restored files? (CLI --restore-force)`,
            { modal: true },
            "Replace",
          );
          if (pick !== "Replace") return;
          result = await restoreExport(engine, picked[0].fsPath, dest[0].fsPath, true);
        }
        vscode.window.showInformationMessage(`Restored ${result.restoredCount} file(s) to ${result.destination}`);
      } catch (err) {
        report(err);
      }
    }),
    vscode.commands.registerCommand("baic.cycleTransport", async () => {
      const current = cfg().get<string>("transport") ?? "tar-gz";
      await cfg().update("transport", current === "tar-gz" ? "text" : "tar-gz", configTarget());
      await scanCmd(true, true);
    }),
    vscode.commands.registerCommand("baic.toggleForceBundle", async () => {
      await toggleSetting("forceBundle");
      filter({ maxFileLines: largeFileLimit() });
    }),
    vscode.commands.registerCommand("baic.toggleForceIgnored", async () => {
      await toggleSetting("forceIgnored");
      await scanCmd(true);
    }),
    vscode.commands.registerCommand("baic.toggleSingleFile", () => toggleSetting("singleFile")),
    vscode.commands.registerCommand("baic.setExcludePaths", async () => {
      const value = await vscode.window.showInputBox({
        prompt: "Exclude paths (comma-separated, like history/,docs/,tests/)",
        value: cfg().get<string>("excludePaths") ?? "",
      });
      if (value === undefined) return;
      await cfg().update("excludePaths", value, configTarget());
      await scanCmd(true);
    }),
    vscode.commands.registerCommand("baic.setForceIncludeFormats", async () => {
      const value = await vscode.window.showInputBox({
        prompt: "Force-include formats for gzip (comma-separated, like .sqlite3)",
        value: cfg().get<string>("forceIncludeFormats") ?? "",
      });
      if (value === undefined) return;
      await cfg().update("forceIncludeFormats", value, configTarget());
      await scanCmd(true);
    }),
    vscode.commands.registerCommand("baic.refresh", () => scanCmd(false)),
    vscode.commands.registerCommand("baic.toggleCategory", (category: string) => then(session()?.toggleCategory(category))),
    vscode.commands.registerCommand("baic.setKeyword", async () => {
      const value = await vscode.window.showInputBox({ prompt: "Keyword to search in file content" });
      if (value === undefined) return;
      filter({ keywords: value });
    }),
    vscode.commands.registerCommand("baic.setNameFilter", async () => {
      const value = await vscode.window.showInputBox({ prompt: "Filename substring filter" });
      if (value === undefined) return;
      filter({ filename: value });
    }),
    vscode.commands.registerCommand("baic.setPathFilter", async () => {
      const value = await vscode.window.showInputBox({
        prompt: "Path chips (comma-separated relative paths or names)",
        value: session()?.filters.paths,
      });
      if (value === undefined) return;
      applyPaths(value);
    }),
    vscode.commands.registerCommand("baic.clearFilters", () => filter(emptyFilters(largeFileLimit()))),
    vscode.commands.registerCommand("baic.selectAllSupported", () => filter(emptyFilters(largeFileLimit()))),
    vscode.commands.registerCommand("baic.chooseFolder", chooseFolder),
    vscode.commands.registerCommand("baic.useProjectFolder", () => useFolder(undefined)),
    vscode.commands.registerCommand("baic.addCurrentFile", () => addPath(vscode.window.activeTextEditor?.document.uri)),
    vscode.commands.registerCommand("baic.addExplorerPath", (uri?: vscode.Uri) => addPath(uri)),
    vscode.commands.registerCommand("baic.generateFiletree", () =>
      writeArtifact("Filetree", (target, options) => target.writeTree(options))),
    vscode.commands.registerCommand("baic.generateGraph", () => {
      const format = cfg().get<string>("writeGraph") === "json" ? "json" : "txt";
      return writeArtifact("Code graph", (target, options) => target.writeGraph(format, options));
    }),
    vscode.commands.registerCommand("baic.openLastExport", async () => {
      if (!current?.lastExport) return;
      await vscode.commands.executeCommand("revealFileInOS", vscode.Uri.file(current.lastExport.outputDir));
    }),
    vscode.commands.registerCommand("baic.openAgentContract", async () => {
      if (!current?.lastExport) return;
      const doc = await vscode.workspace.openTextDocument(current.lastExport.promptPath);
      await vscode.window.showTextDocument(doc);
    }),
    vscode.commands.registerCommand("baic.toggleRedact", () => toggleSetting("redact")),
    vscode.commands.registerCommand("baic.toggleSecrets", () => toggleSetting("includeSecretFiles")),
    vscode.commands.registerCommand("baic.toggleOverview", () => toggleSetting("projectOverview")),
    vscode.commands.registerCommand("baic.cycleGraph", async () => {
      const current = cfg().get<string>("writeGraph") ?? "off";
      const next = current === "off" ? "txt" : current === "txt" ? "json" : "off";
      await cfg().update("writeGraph", next, configTarget());
      refreshAll();
    }),
    vscode.workspace.onDidChangeConfiguration((e) => {
      if (e.affectsConfiguration("baic")) refreshAll();
    }),
  );

  void scanCmd(true);
}

export function deactivate(): void {}
