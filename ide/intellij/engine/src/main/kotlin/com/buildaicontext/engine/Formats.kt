package com.buildaicontext.engine

import java.util.Base64

// Mirrors src/build_ai_context/formats.py: registered binary formats travel as
// Base64 text lines in text bundles and are not subject to line limits.
val BINARY_POLICIES = listOf("include", "skip", "compressed-only")

private const val BINARY_SIZE_WARNING_BYTES = 15L * 1024 * 1024
private val BINARY_FORMATS: Map<String, Long?> = mapOf(".gz" to null, ".pdf" to BINARY_SIZE_WARNING_BYTES)

fun isBinaryFormat(path: String): Boolean = suffixOf(path.substringAfterLast('/')) in BINARY_FORMATS

fun binarySizeWarningBytes(path: String): Long? = BINARY_FORMATS[suffixOf(path.substringAfterLast('/'))]

fun base64Lines(data: ByteArray): List<String> = Base64.getEncoder().encodeToString(data).chunked(76)

data class ExportPlan(val transportFiles: List<SourceFile>, val omittedFiles: List<Map<String, Any?>>)

fun buildExportPlan(files: List<SourceFile>, transport: String, binaryPolicy: String): ExportPlan {
    require(binaryPolicy in BINARY_POLICIES) { "binary_policy must be one of: ${BINARY_POLICIES.joinToString(", ")}" }
    val transportFiles = ArrayList<SourceFile>()
    val omitted = ArrayList<Map<String, Any?>>()
    for (file in files) {
        val binary = isBinaryFormat(file.relPath)
        val reason = when {
            binary && binaryPolicy == "skip" -> "binary_policy_skip"
            binary && binaryPolicy == "compressed-only" && transport == "text" -> "binary_policy_requires_compressed_transport"
            else -> null
        }
        if (reason == null) {
            transportFiles.add(file)
        } else {
            omitted.add(
                linkedMapOf(
                    "path" to file.relPath,
                    "reason" to reason,
                    "content_kind" to if (binary) "binary" else "text",
                    "binary_policy" to binaryPolicy,
                    "transport" to transport,
                ),
            )
        }
    }
    return ExportPlan(transportFiles, omitted)
}

fun binarySizeWarnings(files: List<SourceFile>, transport: String): List<Map<String, Any?>> = files.mapNotNull { file ->
    val threshold = binarySizeWarningBytes(file.relPath) ?: return@mapNotNull null
    if (file.sizeBytes <= threshold) return@mapNotNull null
    val compressed = transport == "tar-gz"
    linkedMapOf(
        "path" to file.relPath,
        "reason" to if (compressed) "large_binary_in_compressed_payload" else "large_binary_base64_expansion",
        "content_kind" to "binary",
        "size_bytes" to file.sizeBytes,
        "threshold_bytes" to threshold,
        "transport" to if (compressed) "tar+gzip+base64" else "text",
        "recommendation" to if (compressed) null else "Use --transport tar-gz to reduce attachment count and avoid Base64 bundle expansion.",
    )
}
