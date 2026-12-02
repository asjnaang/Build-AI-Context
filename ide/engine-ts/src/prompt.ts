import { existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";

export type Transport = "tar-gz" | "text";

const TASK_PLACEHOLDER = "[PASTE THE SPECIFIC FEATURE / BUGFIX / REFACTOR REQUEST HERE]";
const OUTPUT_NAME = "baic_prompt.md";

let promptDirOverride: string | undefined;

export function setPromptDir(path: string): void {
  promptDirOverride = path;
}

export function promptOutputName(): string {
  return OUTPUT_NAME;
}

export function assertTransport(transport: string): Transport {
  if (transport === "tar-gz" || transport === "text") return transport;
  throw new Error("transport must be 'tar-gz' or 'text'");
}

function promptFileName(transport: Transport): string {
  return transport === "text" ? "baic_prompt_text.md" : "baic_prompt_gzip.md";
}

function findSharedPrompt(name: string): string | undefined {
  const starts = [process.cwd(), dirname(process.argv[1] ?? process.cwd())];
  const seen = new Set<string>();
  for (const start of starts) {
    let dir = start;
    for (let i = 0; i < 8; i++) {
      if (seen.has(dir)) break;
      seen.add(dir);
      const candidate = join(dir, "prompts", name);
      if (existsSync(candidate)) return candidate;
      const parent = dirname(dir);
      if (parent === dir) break;
      dir = parent;
    }
  }
  return undefined;
}

function bundledPromptPath(transport: Transport): string {
  const name = promptFileName(transport);
  if (promptDirOverride) {
    const overridden = join(promptDirOverride, name);
    if (existsSync(overridden)) return overridden;
  }
  const shared = findSharedPrompt(name);
  if (shared) return shared;
  throw new Error(`Bundled prompt is missing: ${name}`);
}

export function promptContentForTransport(transport: Transport, task?: string): string {
  const content = readFileSync(bundledPromptPath(transport), "utf8");
  if (task === undefined) return content;
  return content.replace(TASK_PLACEHOLDER, task);
}
