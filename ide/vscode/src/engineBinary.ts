import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync } from "node:fs";
import { join } from "node:path";

/** The `bin/` folder name for a platform; the names match ide/scripts/engine_layout.py. */
export function engineKey(platform: string = process.platform, arch: string = process.arch): string {
  const system = platform === "win32" ? "windows" : platform;
  return `${system}-${arch}`;
}

function sha256(path: string): string {
  return createHash("sha256").update(readFileSync(path)).digest("hex");
}

/** Drop the copies earlier versions left. A copy another window still runs may stay; the next start tries again. */
function removeOtherVersions(folder: string, version: string): void {
  for (const name of readdirSync(folder)) {
    if (name === version) continue;
    try {
      rmSync(join(folder, name), { recursive: true, force: true });
    } catch {
      // still in use
    }
  }
}

/**
 * Check the packaged engine against `bin/SHA256SUMS` and copy it to a folder named for this extension version.
 * The copy keeps an extension update from replacing a running program, and restores the exec bit a zip drops.
 */
export function installEngine(extensionPath: string, storagePath: string, version: string, key = engineKey()): string {
  const name = key.startsWith("windows-") ? "baic.exe" : "baic";
  const packaged = join(extensionPath, "bin", key, name);
  const sums = join(extensionPath, "bin", "SHA256SUMS");
  if (!existsSync(packaged) || !existsSync(sums)) {
    throw new Error(`Build AI Context does not support this platform yet (${key}).`);
  }
  const expected = readFileSync(sums, "utf8")
    .split(/\r?\n/)
    .map((line) => line.split("  "))
    .find(([, member]) => member === `${key}/${name}`)?.[0];
  if (!expected || sha256(packaged) !== expected) {
    throw new Error("The Build AI Context engine is damaged. Reinstall the extension.");
  }
  const folder = join(storagePath, "engine", version, key);
  const target = join(folder, name);
  if (!existsSync(target) || sha256(target) !== expected) {
    mkdirSync(folder, { recursive: true });
    const partial = `${target}.${process.pid}.partial`;
    try {
      copyFileSync(packaged, partial);
      renameSync(partial, target);
    } finally {
      rmSync(partial, { force: true });
    }
  }
  removeOtherVersions(join(storagePath, "engine"), version);
  if (!key.startsWith("windows-")) chmodSync(target, statSync(target).mode | 0o755);
  return target;
}
