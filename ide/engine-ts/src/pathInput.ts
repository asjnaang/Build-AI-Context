import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { isAbsolute, join } from "node:path";

/**
 * Split the Paths input the way the CLI does (scanner.expand_explicit_path_inputs).
 * Line breaks, commas and semicolons always separate paths. Spaces separate them too,
 * except inside the longest run of words that names an existing path, so a folder name
 * with a space stays whole and a missing word never swallows its neighbours.
 * Shared cases: ide/testdata/path-input-cases.json.
 */
export function splitPathInput(raw: string, root?: string): string[] {
  const out: string[] = [];
  const add = (value: string) => {
    const v = value.trim();
    if (v && !out.includes(v)) out.push(v);
  };
  const exists = (candidate: string) => {
    const expanded = candidate.startsWith("~/") ? join(homedir(), candidate.slice(2)) : candidate;
    if (isAbsolute(expanded)) return existsSync(expanded);
    return root ? existsSync(join(root, expanded)) : false;
  };
  for (const line of raw.split(/\r?\n/)) {
    for (const segment of line.split(/[,;]+/)) {
      const words = segment.split(/\s+/).filter(Boolean);
      let start = 0;
      while (start < words.length) {
        let end = start + 1;
        for (let stop = words.length; stop > start + 1; stop--) {
          if (exists(words.slice(start, stop).join(" "))) {
            end = stop;
            break;
          }
        }
        add(words.slice(start, end).join(" "));
        start = end;
      }
    }
  }
  return out;
}

/** Folders the scan must force in when Include ignored paths is on: the saved setting plus the pasted Paths. */
export function forcedScanPaths(forceIgnored: boolean, settingRaw: string, paths: string[], root?: string): string[] {
  if (!forceIgnored) return [];
  const out = splitPathInput(settingRaw, root);
  for (const p of paths) if (!out.includes(p)) out.push(p);
  return out;
}

/** One line for the panel when Paths entries match no file, or "" when every entry matched. */
export function unmatchedPathsNote(missing: string[], forceIgnored: boolean): string {
  if (!missing.length) return "";
  const list = missing.join(", ");
  const head = `${missing.length} ${missing.length === 1 ? "path" : "paths"} matched no files: ${list}.`;
  return forceIgnored
    ? `${head} Check that each path exists inside this workspace.`
    : `${head} Git-ignored folders need Include ignored paths.`;
}
