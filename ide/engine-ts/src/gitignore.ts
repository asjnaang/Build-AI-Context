import { existsSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { GENERATED_FILES_DIR } from "./filetree.ts";

const LEGACY_PATTERNS = new Set([
  "exported_sources**",
  "exported_sources*",
  "exported_sources*/",
  "*_file_tree_*.txt",
  "*_code_graph_*.txt",
  "*_code_graph_*.json",
  ".gapply-logs",
  ".gapply-logs*",
  "git_commit_exports",
  "git_commit_exports/",
]);

// Match the CLI: leave a missing .gitignore alone, and collapse legacy output rules into one .gen_files rule.
export function updateGitignore(root: string, _filetreeName: string): void {
  const gitignorePath = join(root, ".gitignore");
  if (!existsSync(gitignorePath) || !statSync(gitignorePath).isFile()) return;

  const original = readFileSync(gitignorePath, "utf8");
  const lines = original.split(/\r?\n/).filter((line) => !LEGACY_PATTERNS.has(line.trim()));
  if (lines.length && lines[lines.length - 1] === "") lines.pop();
  const generatedPattern = `${GENERATED_FILES_DIR}/**`;
  if (!lines.some((line) => line.trim() === generatedPattern)) {
    if (lines.length && lines[lines.length - 1].trim()) lines.push("");
    lines.push("# Generated files created by build", generatedPattern);
  }
  const updated = `${lines.join("\n")}\n`;
  if (updated !== original) writeFileSync(gitignorePath, updated, "utf8");
}
