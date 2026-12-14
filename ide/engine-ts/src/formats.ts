import { extname } from "node:path";
import type { SourceFile } from "./types.ts";

// Mirrors src/build_ai_context/formats.py: registered binary formats travel as
// Base64 text lines in text bundles and are not subject to line limits.
export const BINARY_POLICIES = ["include", "skip", "compressed-only"] as const;
export type BinaryPolicy = (typeof BINARY_POLICIES)[number];

const BINARY_SIZE_WARNING_BYTES = 15 * 1024 * 1024;
const BINARY_FORMATS: Record<string, { sizeWarningBytes?: number }> = {
  ".gz": {},
  ".pdf": { sizeWarningBytes: BINARY_SIZE_WARNING_BYTES },
};

export function isBinaryFormat(path: string): boolean {
  return extname(path).toLowerCase() in BINARY_FORMATS;
}

export function binarySizeWarningBytes(path: string): number | undefined {
  return BINARY_FORMATS[extname(path).toLowerCase()]?.sizeWarningBytes;
}

export function base64Lines(data: Buffer): string[] {
  const encoded = data.toString("base64");
  const lines: string[] = [];
  for (let i = 0; i < encoded.length; i += 76) lines.push(encoded.slice(i, i + 76));
  return lines;
}

export interface ExportPlan {
  transportFiles: SourceFile[];
  omittedFiles: Array<Record<string, unknown>>;
}

export function buildExportPlan(files: SourceFile[], transport: "text" | "tar-gz", binaryPolicy: string): ExportPlan {
  if (!(BINARY_POLICIES as readonly string[]).includes(binaryPolicy)) {
    throw new Error(`binary_policy must be one of: ${BINARY_POLICIES.join(", ")}`);
  }
  const transportFiles: SourceFile[] = [];
  const omittedFiles: Array<Record<string, unknown>> = [];
  for (const file of files) {
    let reason: string | undefined;
    if (isBinaryFormat(file.relPath)) {
      if (binaryPolicy === "skip") reason = "binary_policy_skip";
      else if (binaryPolicy === "compressed-only" && transport === "text") reason = "binary_policy_requires_compressed_transport";
    }
    if (reason) {
      omittedFiles.push({
        path: file.relPath,
        reason,
        content_kind: isBinaryFormat(file.relPath) ? "binary" : "text",
        binary_policy: binaryPolicy,
        transport,
      });
    } else {
      transportFiles.push(file);
    }
  }
  return { transportFiles, omittedFiles };
}

export function binarySizeWarnings(files: SourceFile[], transport: "text" | "tar-gz"): Array<Record<string, unknown>> {
  return files.flatMap((file) => {
    const threshold = binarySizeWarningBytes(file.relPath);
    if (threshold === undefined || file.sizeBytes <= threshold) return [];
    return [{
      path: file.relPath,
      reason: transport === "tar-gz" ? "large_binary_in_compressed_payload" : "large_binary_base64_expansion",
      content_kind: "binary",
      size_bytes: file.sizeBytes,
      threshold_bytes: threshold,
      transport: transport === "tar-gz" ? "tar+gzip+base64" : "text",
      recommendation: transport === "tar-gz" ? null : "Use --transport tar-gz to reduce attachment count and avoid Base64 bundle expansion.",
    }];
  });
}
