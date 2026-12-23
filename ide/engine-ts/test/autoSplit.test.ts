import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { groupSourcesForSplit, MAX_OUTPUT_BYTES, restoreExport, writeGzipExport, type GzipSource } from "../src/gzip.ts";
import { sha256 } from "../src/tar.ts";
import { scan } from "../src/scan.ts";
import { select } from "../src/select.ts";
import { exportCatalog } from "../src/write.ts";

const spec = JSON.parse(
  readFileSync(path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../testdata/auto-split-cases.json"), "utf8"),
);

function content(index: number, size: number): Buffer {
  const blocks: Buffer[] = [];
  for (let block = 0; block * 32 < size; block++) {
    blocks.push(createHash("sha256").update(`${index}:${block}`).digest());
  }
  return Buffer.concat(blocks).subarray(0, size);
}

function source(index: number, size: number): GzipSource {
  const data = content(index, size);
  return {
    relPath: `f${String(index).padStart(4, "0")}.bin`, category: "config_docs", sizeBytes: size,
    sha256: sha256(data), data, mode: 0o644, encoding: "base64",
  };
}

for (const item of spec.cases) {
  test(`auto split: ${item.name}`, () => {
    const dir = mkdtempSync(path.join(tmpdir(), "baic-auto-"));
    try {
      const sources = (item.files as number[]).map((size, index) => source(index, size));
      const base = { folderName: "ws", timestamp: "20260101T000000", sources, split: false };
      const limit = spec.split_payload_max_bytes as number;
      let maxOutputBytes = item.max_output_bytes as number | undefined;
      if (maxOutputBytes === undefined) {
        mkdirSync(path.join(dir, "probe"));
        const probe = writeGzipExport({ ...base, outputDir: path.join(dir, "probe") });
        maxOutputBytes = statSync(probe.payloadPaths[0]!).size + item.at_payload_size;
      }
      const result = writeGzipExport({ ...base, outputDir: dir, maxOutputBytes, splitPayloadMaxBytes: limit });
      assert.equal(result.autoSplit, item.split);
      assert.equal("payload_part" in result.archiveEntries[0]!, item.split);
      if (!item.split) assert.equal(result.payloadPaths.length, 1);
      assert.ok(result.payloadPaths.every((file) => /_part_\d{3}_of_\d{3}_/.test(file) === item.split));
      for (const file of result.payloadPaths) assert.ok(statSync(file).size <= limit);
      writeFileSync(path.join(dir, "ws_manifest_1.json"), JSON.stringify({
        archive_entries: result.archiveEntries,
        transport: { format: "tar+gzip+base64", payloads: result.payloadRecords, reassembly: result.reassembly },
      }));
      const restored = path.join(dir, "restored");
      assert.equal(restoreExport(dir, restored, true).restoredCount, sources.length);
      for (const s of sources) assert.deepEqual(readFileSync(path.join(restored, s.relPath)), s.data);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
}

test("split groups are filled in path order up to the limit", () => {
  const sources = Array.from({ length: 40 }, (_, index) => source(index, 1500));
  const groups = groupSourcesForSplit(sources, 20_000);
  assert.deepEqual(groups.flat().map((s) => s.relPath), sources.map((s) => s.relPath));
  assert.ok(groups.length > 2);
  assert.ok(groups.slice(0, -1).every((group) => group.length === groups[0]!.length));
});

test("an export over 19.7 MB is written as parts with split off, and says so in the manifest", async () => {
  const dir = mkdtempSync(path.join(tmpdir(), "baic-auto-ws-"));
  const out = mkdtempSync(path.join(tmpdir(), "baic-auto-out-"));
  try {
    for (let index = 0; index < 6; index++) {
      const text = content(index, 2_500_000).toString("base64").replace(/(.{76})/g, "$1\n");
      writeFileSync(path.join(dir, `blob_${index}.txt`), `${text}\n`);
    }
    const catalog = await scan(dir, { includeSecretFiles: false });
    const selection = select(catalog, { categories: [], paths: [], nameFilters: [], keywords: [] });
    const result = await exportCatalog(catalog, selection, {
      outputDir: out, maxFileLines: 0, redact: false, projectOverview: false, updateGitignore: false, transport: "tar-gz",
    });
    const { transport } = JSON.parse(readFileSync(result.manifestPath, "utf8"));
    assert.equal(transport.split, true);
    assert.deepEqual(transport.auto_split, { reason: "single payload over the output cap", max_output_bytes: MAX_OUTPUT_BYTES });
    assert.ok(result.bundlePaths.length >= 2);
    assert.equal(restoreExport(out, path.join(out, "restored"), true).restoredCount, 6);
  } finally {
    rmSync(dir, { recursive: true, force: true });
    rmSync(out, { recursive: true, force: true });
  }
});
