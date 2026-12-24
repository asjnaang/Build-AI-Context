package com.buildaicontext.engine

import java.nio.file.Path
import java.time.Clock
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter

/** Same directory the CLI uses for every generated export, filetree, and graph. */
const val GENERATED_FILES_DIR = ".gen_files"

private val TIMESTAMP_FMT: DateTimeFormatter =
    DateTimeFormatter.ofPattern("yyyyMMdd'T'HHmmss'Z'").withZone(ZoneOffset.UTC)

fun generateTimestamp(clock: Clock = Clock.systemUTC()): String {
    return TIMESTAMP_FMT.format(clock.instant())
}

fun isTimestamp(s: String): Boolean = Regex("^\\d{8}T\\d{6}Z$").matches(s)

fun extractTimestampFromDirName(dirName: String): String {
    val last = dirName.substringAfterLast('_')
    return if (isTimestamp(last)) last else generateTimestamp()
}

fun sanitizeOutputDirName(root: String): String {
    val timestamp = generateTimestamp()
    val projectName = Path.of(root).fileName.toString().replace(" ", "_").ifEmpty { "project" }
    return "${loadPolicy().defaultOutputDir}_${projectName}_$timestamp"
}

private fun filetreeLayout(files: List<SourceFile>, root: String): Pair<List<String>, List<TextSection>> {
    val paths = files.map { it.relPath }.sortedWith { a, b -> a.compareTo(b) }
    val typeCounts = LinkedHashMap<String, Int>()
    for (source in files) {
        typeCounts[source.category] = (typeCounts[source.category] ?: 0) + 1
    }
    val rootPath = Path.of(root).fileName.toString().replace(" ", "_").ifEmpty { "project" }
    return listOf("root: $rootPath", "file_count: ${paths.size}") to listOf(
        TextSection("paths:", paths.map { "$it," }),
        TextSection("types:", typeCounts.keys.sorted().map { "$it: ${typeCounts[it]}" }),
    )
}

fun generateFiletree(files: List<SourceFile>, root: String): String {
    val (header, sections) = filetreeLayout(files, root)
    return renderUnsplit(header, sections)
}

/** The filetree whole, or as parts that each fit [maxBytes]. */
internal fun generateFiletreeParts(files: List<SourceFile>, root: String, maxBytes: Int?): List<String> {
    val (header, sections) = filetreeLayout(files, root)
    return splitText(header, sections, maxBytes)
}

/** The filetree as the first text bundle embeds it. */
internal fun filetreeBlock(content: String): String {
    val rule = "=".repeat(60)
    return "$rule\n===== FILETREE: Project Structure =====\n$rule\n$content\n$rule\n===== END FILETREE =====\n$rule\n"
}

/** Bytes the filetree takes in the first text bundle. */
internal fun embeddedBytes(content: String): Int = if (content.isEmpty()) 0 else utf8Size(filetreeBlock(content))

/** The filetree to embed, or the parts to write beside the bundles when it is too large for one; one is empty. */
internal fun filetreeForText(files: List<SourceFile>, root: String, maxBytes: Int?): Pair<String, List<String>> {
    val content = generateFiletree(files, root)
    if (maxBytes == null || embeddedBytes(content) <= maxBytes) return content to emptyList()
    return "" to generateFiletreeParts(files, root, maxBytes)
}
