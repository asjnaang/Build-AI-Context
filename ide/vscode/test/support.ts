import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import type { TestContext } from "node:test";
import { fileURLToPath } from "node:url";
import { Engine } from "../src/engine.ts";
import { WorkspaceSession, type ScanOptions } from "../src/session.ts";

const here = path.dirname(fileURLToPath(import.meta.url));
export const workspaces = path.resolve(here, "../../testdata/workspaces");

/** The engine under test: BAIC_ENGINE, or the newest local cargo build. */
export function engineProgram(): string {
  const name = process.platform === "win32" ? "baic.exe" : "baic";
  const found = [process.env.BAIC_ENGINE, ...["release", "debug"].map((mode) => path.resolve(here, "../../../target", mode, name))]
    .find((candidate) => candidate && existsSync(candidate));
  if (!found) throw new Error("Build the engine first: cargo build -p baic");
  return path.resolve(found);
}

export function startEngine(t: TestContext): Engine {
  const engine = new Engine({ binary: engineProgram, client: "test 0" });
  t.after(() => engine.dispose());
  return engine;
}

export const scanDefaults: ScanOptions = {
  includeSecretFiles: false,
  forcedPaths: "",
  forceIncludeFormats: [],
  excludeFormats: "",
  excludePaths: "",
  transport: "tar-gz",
};

export async function openSession(
  t: TestContext,
  root: string,
  options: Partial<ScanOptions> = {},
  maxFileLines = 3000,
): Promise<WorkspaceSession> {
  const session = new WorkspaceSession(startEngine(t), root, maxFileLines);
  await session.open({ ...scanDefaults, ...options });
  return session;
}

export function files(session: WorkspaceSession, checkedOnly = false): string[] {
  return session.rows.rows.filter((row) => !row.folder && (!checkedOnly || row.checked)).map((row) => row.relPath);
}

export function tempWorkspace(t: TestContext, content: Record<string, string>): string {
  const base = mkdtempSync(path.join(tmpdir(), "baic-vscode-"));
  t.after(() => rmSync(base, { recursive: true, force: true }));
  for (const [name, text] of Object.entries(content)) {
    mkdirSync(path.dirname(path.join(base, name)), { recursive: true });
    writeFileSync(path.join(base, name), text);
  }
  return base;
}
