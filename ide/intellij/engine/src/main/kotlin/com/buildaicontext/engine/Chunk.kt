package com.buildaicontext.engine

fun bundleHeader(chunk: FileChunk): String {
    return (
        "=".repeat(60) + "\n" +
            "===== BEGIN FILE: ${chunk.relPath} =====\n" +
            "# category : ${chunk.category}\n" +
              "# encoding : ${chunk.encoding}\n" +
            "# chunk : ${chunk.chunkIndex}/${chunk.chunkCount}\n" +
            "# line_range : ${chunk.startLine}-${chunk.endLine}\n" +
            "# total_lines : ${chunk.totalFileLines}\n" +
            "=".repeat(60) + "\n"
        )
}

fun bundleFooter(chunk: FileChunk): String {
    return (
        "=".repeat(60) + "\n" +
            "===== END FILE: ${chunk.relPath} (chunk ${chunk.chunkIndex}/${chunk.chunkCount}) =====\n" +
            "=".repeat(60) + "\n"
        )
}

fun renderChunkBlock(chunk: FileChunk, redact: Boolean): String {
    val parts = ArrayList<String>()
    parts.add(bundleHeader(chunk))
    for (line in chunk.lines) {
        parts.add((if (redact) redactText(line) else line) + "\n")
    }
    parts.add(bundleFooter(chunk))
    return parts.joinToString("")
}

/** Bytes a chunk's header and footer can take, with room for the largest numbers. */
private fun chunkFrameBytes(source: SourceFile): Int {
    val top = 999_999_999
    return utf8Size(renderChunkBlock(FileChunk(source.relPath, source.category, top, top, top, top, top, emptyList(), source.encoding), false))
}

fun chunkOverheadLines(redact: Boolean): Int {
    val dummy = FileChunk(
        relPath = "dummy.py",
        category = "python",
        chunkIndex = 1,
        chunkCount = 1,
        startLine = 1,
        endLine = 1,
        totalFileLines = 1,
        lines = listOf("x"),
    )
    return splitLines(renderChunkBlock(dummy, redact)).size - 1
}

fun splitIntoChunks(
    files: List<SourceFile>,
    maxLines: Int,
    redact: Boolean,
    maxFileLines: Int?,
    maxBytes: Int? = null,
): Pair<List<FileChunk>, List<Map<String, Any?>>> {
    val policy = loadPolicy()
    val chunks = ArrayList<FileChunk>()
    val skipped = ArrayList<Map<String, Any?>>()
    val overhead = chunkOverheadLines(redact)
    val skipThreshold = maxFileLines ?: policy.largeFileSkipLines

    for (source in files) {
        var lines = source.lines
        val totalLines = lines.size
        if (totalLines == 0) continue

        val lineLimitsApply = !isBinaryFormat(source.relPath)
        if (lineLimitsApply && skipThreshold > 0 && totalLines >= skipThreshold) {
            skipped.add(
                linkedMapOf(
                    "path" to source.relPath,
                    "reason" to "large_file_exceeds_skip_threshold",
                    "line_count" to totalLines,
                    "threshold" to skipThreshold,
                ),
            )
            continue
        }

        // Before cutting: a private key can run from one chunk into the next.
        if (redact) lines = maskPrivateKeys(lines)
        val costs = if (maxBytes == null) null else {
            lines.map { utf8Size(if (redact) redactText(it) else it) + 1 }
        }
        val room = if (maxBytes == null) 0 else maxBytes - chunkFrameBytes(source)
        // A single line over the limit cannot be cut, so its file is left out and named.
        if (costs != null && costs.max() > room) {
            skipped.add(
                linkedMapOf(
                    "path" to source.relPath,
                    "reason" to "line_exceeds_max_bytes",
                    "line_count" to totalLines,
                    "max_bytes" to maxBytes,
                ),
            )
            continue
        }

        if (lineLimitsApply && totalLines >= policy.largeFileWarnLines) {
            skipped.add(
                linkedMapOf(
                    "path" to source.relPath,
                    "reason" to "large_file_warning",
                    "line_count" to totalLines,
                    "threshold" to policy.largeFileWarnLines,
                ),
            )
        }

        var effectiveMax = maxLines - overhead
        if (effectiveMax <= 0) effectiveMax = maxLines

        val ranges = ArrayList<Pair<Int, Int>>()
        var start = 0
        var size = 0L
        for (number in 0 until totalLines) {
            val cost = costs?.get(number) ?: 0
            if (number > start && (number - start >= effectiveMax || (costs != null && size + cost > room))) {
                ranges.add(start to number)
                start = number
                size = 0
            }
            size += cost
        }
        ranges.add(start to totalLines)
        ranges.forEachIndexed { index, (from, to) ->
            chunks.add(
                FileChunk(
                    relPath = source.relPath,
                    category = source.category,
                    encoding = source.encoding,
                    chunkIndex = index + 1,
                    chunkCount = ranges.size,
                    startLine = from + 1,
                    endLine = to,
                    totalFileLines = totalLines,
                    lines = lines.subList(from, to),
                ),
            )
        }
    }
    return chunks to skipped
}

fun packChunks(
    chunks: List<FileChunk>,
    maxLines: Int,
    redact: Boolean,
    maxBytes: Int? = null,
    firstBundleBytes: Int = 0,
): Pair<List<List<FileChunk>>, List<Map<String, Any?>>> {
    val bundles = ArrayList<List<FileChunk>>()
    val skipped = ArrayList<Map<String, Any?>>()
    var current = ArrayList<FileChunk>()
    var currentLines = 0
    var currentBytes = firstBundleBytes
    val overhead = chunkOverheadLines(redact)

    for (chunk in chunks) {
        val chunkLines = chunk.lines.size
        val totalNeeded = chunkLines + overhead
        if (totalNeeded > maxLines) {
            skipped.add(
                linkedMapOf(
                    "path" to chunk.relPath,
                    "reason" to "chunk_exceeds_max_lines",
                    "line_count" to chunkLines,
                    "max_lines" to maxLines,
                ),
            )
            continue
        }
        val bytes = if (maxBytes == null) 0 else utf8Size(renderChunkBlock(chunk, redact))
        val overLines = currentLines + totalNeeded > maxLines && current.isNotEmpty()
        val overBytes = maxBytes != null && currentBytes > 0 && currentBytes + bytes > maxBytes
        if (overLines || overBytes) {
            bundles.add(current)
            current = ArrayList()
            currentLines = 0
            currentBytes = 0
        }
        current.add(chunk)
        currentLines += totalNeeded
        currentBytes += bytes
    }
    if (current.isNotEmpty()) bundles.add(current)
    return bundles to skipped
}
