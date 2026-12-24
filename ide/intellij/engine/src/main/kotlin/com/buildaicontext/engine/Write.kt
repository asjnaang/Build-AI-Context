package com.buildaicontext.engine

import java.nio.file.Files
import java.nio.file.Path
import java.time.Instant

private const val MANIFEST_SCHEMA_VERSION = 6

private fun throwIfCanceled(isCanceled: () -> Boolean) {
    if (isCanceled()) throw EngineCanceled()
}

private fun resolveOutputDir(root: String, outputDir: String?): Path {
    if (!outputDir.isNullOrBlank()) {
        val requested = Path.of(outputDir)
        return if (requested.isAbsolute) requested else Path.of(root).resolve(requested)
    }
    return generatedPath(root, sanitizeOutputDirName(root))
}

/** A file or export folder in .gen_files. A checkout can carry links with these names, so none is written through. */
private fun generatedPath(root: String, name: String): Path {
    val output = Path.of(root).resolve(GENERATED_FILES_DIR)
    require(!Files.isSymbolicLink(output)) { "$output is a link. Remove it, or set an output folder." }
    Files.createDirectories(output)
    val path = output.resolve(name)
    val holdsLinks = Files.isDirectory(path) && Files.list(path).use { items -> items.anyMatch(Files::isSymbolicLink) }
    require(!Files.isSymbolicLink(path) && !holdsLinks) { "$path is a link or holds links. Remove it and try again." }
    return path
}

fun exportCatalog(catalog: Catalog, selection: Selection, options: ExportOptions): ExportResult {
    throwIfCanceled(options.isCanceled)
    val policy = loadPolicy()
    val root = catalog.workspace
    val files = if (options.includeSecretFiles) {
        selection.files
    } else {
        selection.files.filterNot { pathMatchesAnyPattern(it.relPath, policy.defaultSecretPatterns) }
    }
    val effective = selection.copy(files = files)
    val transportEarly = if (options.transport == "text") "text" else "tar-gz"
    val plan = buildExportPlan(files, transportEarly, options.binaryPolicy)
    val transportFiles = plan.transportFiles
    val maxLines = policy.bundleMaxLines
    val maxFileLines = if (options.forceBundle) 0 else options.maxFileLines
    val transport = if (options.transport == "text") "text" else "tar-gz"
    if (transport == "tar-gz" && options.redact) {
        throw IllegalArgumentException("--redact requires --transport text")
    }
    val outDirEarly = resolveOutputDir(root, options.outputDir)
    Files.createDirectories(outDirEarly)
    val timestampEarly = extractTimestampFromDirName(outDirEarly.fileName.toString())
    val folderNameEarly = Path.of(root).fileName.toString().replace(" ", "_")
    if (transport == "tar-gz") {
        throwIfCanceled(options.isCanceled)
        val promptPath = outDirEarly.resolve("baic_prompt.md")
        Files.writeString(promptPath, loadPromptMd("tar-gz", options.task))
        val gzipSources = transportFiles.map {
            GzipSource(
                relPath = it.relPath,
                category = it.category,
                sizeBytes = it.sizeBytes,
                sha256 = it.sha256,
                data = if (it.snapshotBytes.isNotEmpty()) it.snapshotBytes else it.lines.joinToString("\n").toByteArray(),
                mode = it.mode,
                encoding = it.encoding,
            )
        }
        val gzip = writeGzipExport(
            outDirEarly, folderNameEarly, timestampEarly, gzipSources,
            noSplit = options.noSplit, isCanceled = options.isCanceled,
        )
        val warnings = transportFiles.filter { maxFileLines > 0 && it.lineCount >= options.maxFileLines }.map {
            mapOf("path" to it.relPath, "reason" to "large_file_warning", "line_count" to it.lineCount, "threshold" to options.maxFileLines)
        } + binarySizeWarnings(transportFiles, transport)
        val firstPayload = gzip.payloadRecords.first()
        val manifest = linkedMapOf<String, Any?>(
            "tool" to "build-ai-context",
            "schema_version" to MANIFEST_SCHEMA_VERSION,
            "created_at_utc" to Instant.now().toString(),
            "project_root" to Path.of(root).fileName?.toString().orEmpty(),
            "max_lines_per_bundle" to maxLines,
            "max_file_lines" to maxFileLines,
            "bundle_count" to 0,
            "skip_secret_like_files" to !options.includeSecretFiles,
            "selection" to linkedMapOf(
                "selection_mode" to selection.metadata.selectionMode,
                "selected_categories" to selection.metadata.selectedCategories,
                "selected_paths" to selection.metadata.selectedPaths,
                "name_filters" to selection.metadata.nameFilters,
                "missing_paths" to selection.metadata.missingPaths,
                "excluded_paths" to selection.metadata.excludedPaths,
                "excluded_formats" to selection.metadata.excludedFormats,
            ),
            "transport_policy" to linkedMapOf(
                "transport" to transport,
                "binary_policy" to options.binaryPolicy,
                "omitted_files" to plan.omittedFiles,
            ),
            "filetree" to "${folderNameEarly}_file_tree_$timestampEarly.txt",
            "summary" to linkedMapOf(
                "selected_file_count" to effective.files.size,
                "selected_total_lines" to effective.files.sumOf { it.lineCount },
                "selected_total_bytes" to effective.files.sumOf { it.sizeBytes },
                "transported_file_count" to gzip.archiveEntries.size,
                "transported_total_bytes" to gzip.archiveEntries.sumOf { (it["size_bytes"] as? Number)?.toLong() ?: 0L },
                "policy_omitted_count" to plan.omittedFiles.size,
                "skipped_counts" to catalog.skipped,
                "skipped_during_pack_count" to 0,
                "warning_count" to warnings.size,
            ),
            "skipped_during_pack" to emptyList<Any?>(),
            "warnings" to warnings,
            "bundles" to emptyList<Any?>(),
            "payload_count" to gzip.payloadRecords.size,
            "archive_entries" to gzip.archiveEntries,
            "transport" to linkedMapOf(
                "format" to "tar+gzip+base64",
                "split" to gzip.autoSplit,
                "payload_count" to gzip.payloadRecords.size,
                "payloads" to gzip.payloadRecords,
                "deterministic" to true,
                "reassembly" to gzip.reassembly,
            ) + firstPayload.filterKeys { it !in setOf("part", "part_count") } +
                if (gzip.autoSplit) {
                    mapOf("auto_split" to linkedMapOf(
                        "reason" to "single payload over the output cap", "max_output_bytes" to MAX_OUTPUT_BYTES,
                    ))
                } else {
                    emptyMap()
                },
        )
        val manifestPath = outDirEarly.resolve("${folderNameEarly}_manifest_$timestampEarly.json")
        Files.writeString(manifestPath, Json.stringifyManifest(manifest) + "\n")
        if (options.updateGitignore) updateGitignore(root, "${folderNameEarly}_file_tree_$timestampEarly.txt")
        return ExportResult(
            outputDir = outDirEarly.toString(),
            manifestPath = manifestPath.toString(),
            bundlePaths = gzip.payloadPaths,
            filetreeEmbedded = true,
            promptPath = promptPath.toString(),
            filesExported = gzip.logicalPaths.size,
            bundlesCreated = gzip.payloadRecords.size,
            warnings = warnings,
            skippedDuringPack = emptyList(),
            oversized = oversizedMessages(gzip.payloadPaths + manifestPath.toString()),
        )
    }
    val maxBytes = if (options.noSplit) null else MAX_OUTPUT_BYTES
    val (filetreeContent, filetreeParts) = filetreeForText(catalog.files, root, maxBytes)
    val (chunks, splitSkipped) = splitIntoChunks(
        transportFiles,
        maxLines,
        options.redact,
        maxFileLines,
        maxBytes,
    )
    throwIfCanceled(options.isCanceled)
    val warnings = splitSkipped.filter { it["reason"] == "large_file_warning" } + binarySizeWarnings(transportFiles, transport)
    val skippedDuringSplit = splitSkipped.filter { it["reason"] != "large_file_warning" }
    val (packedBundles, packedSkipped) = packChunks(chunks, maxLines, options.redact, maxBytes, embeddedBytes(filetreeContent))
    val skippedDuringPack = skippedDuringSplit + packedSkipped

    val outDir = resolveOutputDir(root, options.outputDir)
    Files.createDirectories(outDir)
    val timestamp = extractTimestampFromDirName(outDir.fileName.toString())
    val folderName = Path.of(root).fileName.toString().replace(" ", "_")
    val filetreeName = "${folderName}_file_tree_$timestamp.txt"

    val sourceLookup = transportFiles.associateBy { it.relPath }
    val manifest = linkedMapOf<String, Any?>(
        "tool" to "build-ai-context",
        "schema_version" to MANIFEST_SCHEMA_VERSION,
        "created_at_utc" to Instant.now().toString(),
        "project_root" to Path.of(root).fileName?.toString().orEmpty(),
        "max_lines_per_bundle" to maxLines,
        "max_file_lines" to options.maxFileLines,
        "bundle_count" to packedBundles.size,
        "skip_secret_like_files" to !options.includeSecretFiles,
        "selection" to linkedMapOf(
            "selection_mode" to selection.metadata.selectionMode,
            "selected_categories" to selection.metadata.selectedCategories,
            "selected_paths" to selection.metadata.selectedPaths,
            "name_filters" to selection.metadata.nameFilters,
            "missing_paths" to selection.metadata.missingPaths,
            "excluded_paths" to selection.metadata.excludedPaths,
            "excluded_formats" to selection.metadata.excludedFormats,
        ),
        "transport_policy" to linkedMapOf(
            "transport" to transport,
            "binary_policy" to options.binaryPolicy,
            "omitted_files" to plan.omittedFiles,
        ),
        "filetree" to filetreeName,
        "summary" to linkedMapOf(
            "selected_file_count" to effective.files.size,
            "selected_total_lines" to effective.files.sumOf { it.lineCount },
            "selected_total_bytes" to effective.files.sumOf { it.sizeBytes },
            "transported_file_count" to transportFiles.size,
            "transported_total_bytes" to transportFiles.sumOf { it.sizeBytes },
            "policy_omitted_count" to plan.omittedFiles.size,
            "skipped_counts" to catalog.skipped,
            "skipped_during_pack_count" to skippedDuringPack.size,
            "warning_count" to warnings.size,
        ),
        "skipped_during_pack" to skippedDuringPack,
        "warnings" to warnings,
        "bundles" to ArrayList<Any?>(),
    )

    val promptPath = outDir.resolve("baic_prompt.md")
    Files.writeString(promptPath, loadPromptMd("text", options.task))

    if (filetreeParts.isNotEmpty()) {
        manifest["filetree_files"] = writeParts(outDir.resolve(filetreeName), filetreeParts).map { it.fileName.toString() }
    }
    val bundlePaths = ArrayList<String>()
    val exportedRels = LinkedHashSet<String>()
    packedBundles.forEachIndexed { index0, bundle ->
        throwIfCanceled(options.isCanceled)
        val index = index0 + 1
        val bundleName = "${folderName}_bundle_${index.toString().padStart(3, '0')}_$timestamp.txt"
        val bundlePath = outDir.resolve(bundleName)
        val textParts = ArrayList<String>()
        var nextBundleLine = 1
        val bundleFiles = ArrayList<Map<String, Any?>>()

        if (index == 1 && filetreeContent.isNotEmpty()) {
            val block = filetreeBlock(filetreeContent)
            textParts.add(block)
            val filetreeLineCount = splitLines(block).size
            bundleFiles.add(
                linkedMapOf(
                    "path" to filetreeName,
                    "category" to "filetree",
                    "size_bytes" to utf8Size(filetreeContent).toLong(),
                    "sha256" to "",
                    "total_file_lines" to filetreeLineCount,
                    "chunk_index" to 1,
                    "chunk_count" to 1,
                    "file_start_line" to 1,
                    "file_end_line" to filetreeLineCount,
                    "file_line_count" to filetreeLineCount,
                    "bundle_start_line" to 1,
                    "bundle_end_line" to filetreeLineCount,
                    "bundle_line_count" to filetreeLineCount,
                ),
            )
            nextBundleLine = filetreeLineCount + 1
        }

        for (chunk in bundle) {
            throwIfCanceled(options.isCanceled)
            val source = sourceLookup[chunk.relPath] ?: continue
            exportedRels.add(chunk.relPath)
            val blockText = renderChunkBlock(chunk, options.redact)
            val blockLineCount = splitLines(blockText).size
            val bundleStartLine = nextBundleLine
            val bundleEndLine = nextBundleLine + blockLineCount - 1
            nextBundleLine = bundleEndLine + 1
            textParts.add(blockText)
            bundleFiles.add(
                linkedMapOf(
                    "path" to chunk.relPath,
                    "category" to chunk.category,
                    "encoding" to chunk.encoding,
                    "size_bytes" to source.sizeBytes,
                    "sha256" to source.sha256,
                    "total_file_lines" to source.lineCount,
                    "chunk_index" to chunk.chunkIndex,
                    "chunk_count" to chunk.chunkCount,
                    "file_start_line" to chunk.startLine,
                    "file_end_line" to chunk.endLine,
                    "file_line_count" to chunk.lines.size,
                    "bundle_start_line" to bundleStartLine,
                    "bundle_end_line" to bundleEndLine,
                    "bundle_line_count" to blockLineCount,
                ),
            )
        }

        Files.writeString(bundlePath, textParts.joinToString(""))
        bundlePaths.add(bundlePath.toString())
        @Suppress("UNCHECKED_CAST")
        (manifest["bundles"] as MutableList<Any?>).add(linkedMapOf("bundle" to bundleName, "files" to bundleFiles))
    }

    val manifestName = "${folderName}_manifest_$timestamp.json"
    val manifestPath = outDir.resolve(manifestName)
    Files.writeString(manifestPath, Json.stringifyManifest(manifest))

    var overviewPath: String? = null
    if (options.projectOverview) {
        overviewPath = writeProjectOverview(
            root,
            catalog.files,
            effective.files,
            outDir.toString(),
            selection.metadata,
            manifestName,
        )
    }

    var graphPaths = emptyList<String>()
    if (!options.writeGraph.isNullOrBlank()) {
        throwIfCanceled(options.isCanceled)
        val target = outDir.resolve("${folderName}_code_graph_$timestamp.${options.writeGraph}")
        val graph = writeParts(target, generateGraphParts(catalog.files, root, options.writeGraph, maxBytes))
        writePartsPrompt(listOf("Code graph" to graph), outDir, folderName, timestamp, options.task)
        graphPaths = graph.map { it.toString() }
    }

    throwIfCanceled(options.isCanceled)
    if (options.updateGitignore) updateGitignore(root, filetreeName)

    return ExportResult(
        outputDir = outDir.toString(),
        manifestPath = manifestPath.toString(),
        bundlePaths = bundlePaths,
        filetreeEmbedded = filetreeParts.isEmpty(),
        graphPaths = graphPaths,
        overviewPath = overviewPath,
        promptPath = promptPath.toString(),
        filesExported = exportedRels.size,
        bundlesCreated = packedBundles.size,
        warnings = warnings,
        skippedDuringPack = skippedDuringPack,
        oversized = oversizedMessages(bundlePaths + graphPaths + manifestPath.toString()),
    )
}

private fun writeStandalone(
    catalog: Catalog,
    label: String,
    fileName: (folder: String, timestamp: String) -> String,
    parts: List<String>,
    shouldUpdateGitignore: Boolean,
): ArtifactResult {
    val timestamp = generateTimestamp()
    val folderName = Path.of(catalog.workspace).fileName.toString().replace(" ", "_")
    val name = fileName(folderName, timestamp)
    val target = generatedPath(catalog.workspace, name)
    val written = writeParts(target, parts)
    val prompt = writePartsPrompt(listOf(label to written), target.parent, folderName, timestamp)
    if (shouldUpdateGitignore) updateGitignore(catalog.workspace, name)
    val paths = written.map { it.toString() }
    return ArtifactResult(paths, prompt?.toString(), oversizedMessages(paths))
}

fun writeStandaloneFiletree(
    catalog: Catalog,
    shouldUpdateGitignore: Boolean = true,
    maxBytes: Int? = MAX_OUTPUT_BYTES,
): ArtifactResult = writeStandalone(
    catalog,
    "File tree",
    { folder, timestamp -> "${folder}_file_tree_$timestamp.txt" },
    generateFiletreeParts(catalog.files, catalog.workspace, maxBytes),
    shouldUpdateGitignore,
)

fun writeStandaloneGraph(
    catalog: Catalog,
    format: String,
    shouldUpdateGitignore: Boolean = true,
    maxBytes: Int? = MAX_OUTPUT_BYTES,
): ArtifactResult = writeStandalone(
    catalog,
    "Code graph",
    { folder, timestamp -> "${folder}_code_graph_$timestamp.$format" },
    generateGraphParts(catalog.files, catalog.workspace, format, maxBytes),
    shouldUpdateGitignore,
)
