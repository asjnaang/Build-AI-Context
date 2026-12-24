package com.buildaicontext.engine

import java.nio.file.Files
import java.nio.file.Path

/** No generated file is over this size unless "Single file" is on (CLI sizecap.MAX_OUTPUT_BYTES). */
const val MAX_OUTPUT_BYTES = 19_900_000
private const val MIN_PART_BYTES = 19_700_000
private const val PART_DIGITS = 999_999

internal data class TextSection(val heading: String, val blocks: List<String>)

internal fun utf8Size(text: String): Int = text.toByteArray(Charsets.UTF_8).size

internal fun renderUnsplit(header: List<String>, sections: List<TextSection>): String =
    (header + sections.flatMap { listOf("", it.heading) + it.blocks }).joinToString("\n")

/** Cut an oversized multi-line block at line ends, repeating its first line. */
private fun splitBlock(block: String, limit: Int): List<String> {
    val lines = block.split("\n")
    val head = lines.first()
    val pieces = ArrayList<String>()
    var current = arrayListOf(head)
    var size = utf8Size(head)
    for (line in lines.drop(1)) {
        val cost = utf8Size(line) + 1
        if (current.size > 1 && size + cost > limit) {
            pieces.add(current.joinToString("\n"))
            current = arrayListOf(head)
            size = utf8Size(head)
        }
        current.add(line)
        size += cost
    }
    pieces.add(current.joinToString("\n"))
    return pieces
}

/** The output whole if it fits or [maxBytes] is null, else parts that each fit (CLI sizecap.split_text). */
internal fun splitText(
    header: List<String>,
    sections: List<TextSection>,
    maxBytes: Int? = MAX_OUTPUT_BYTES,
    minBytes: Int = MIN_PART_BYTES,
): List<String> {
    val whole = renderUnsplit(header, sections)
    if (maxBytes == null || utf8Size(whole) <= maxBytes) return listOf(whole)
    val base = utf8Size(header.joinToString("\n")) + 1 + "part: $PART_DIGITS/$PART_DIGITS".length
    val pieceLimit = maxOf(1, minOf(maxBytes - base - 64, maxBytes - minOf(minBytes, maxBytes) - 64))
    val parts = ArrayList<List<Pair<Int, String>>>()
    var current = ArrayList<Pair<Int, String>>()
    var size = base
    var open = -1
    sections.forEachIndexed { index, section ->
        val headingCost = 2 + utf8Size(section.heading)
        for (block in section.blocks) {
            for (piece in if (utf8Size(block) > pieceLimit) splitBlock(block, pieceLimit) else listOf(block)) {
                val pieceSize = utf8Size(piece)
                var cost = 1 + pieceSize + if (open == index) 0 else headingCost
                if (current.isNotEmpty() && size + cost > maxBytes) {
                    parts.add(current)
                    current = ArrayList()
                    size = base
                    cost = 1 + pieceSize + headingCost
                }
                current.add(index to piece)
                size += cost
                open = index
            }
        }
    }
    if (current.isNotEmpty() || parts.isEmpty()) parts.add(current)
    return parts.mapIndexed { number, part ->
        val lines = ArrayList(header)
        lines.add("part: ${number + 1}/${parts.size}")
        var last = -1
        for ((index, piece) in part) {
            if (index != last) {
                lines.add("")
                lines.add(sections[index].heading)
                last = index
            }
            lines.add(piece)
        }
        lines.joinToString("\n")
    }
}

private fun itemText(item: Any?): String = Json.stringify(item).split("\n").joinToString("\n") { "    $it" }

/** Cut a catalog entry with very many symbols into entries for the same path. */
private fun splitItem(item: Map<String, Any?>, limit: Int): List<Map<String, Any?>> {
    val symbols = item["symbols"] as? List<*> ?: return listOf(item)
    val emptyCost = utf8Size(itemText(item + ("symbols" to emptyList<Any?>()))) + 2
    val pieces = ArrayList<Map<String, Any?>>()
    var current = ArrayList<Any?>()
    var size = emptyCost
    for (symbol in symbols) {
        val text = Json.stringify(symbol)
        val cost = utf8Size(text) + 8 * (text.count { it == '\n' } + 1) + 2
        if (current.isNotEmpty() && size + cost > limit) {
            pieces.add(item + ("symbols" to current))
            current = ArrayList()
            size = emptyCost
        }
        current.add(symbol)
        size += cost
    }
    pieces.add(item + ("symbols" to current))
    return pieces
}

/** JSON output whole if it fits or [maxBytes] is null, else valid JSON parts (CLI sizecap.split_json). */
internal fun splitJson(
    header: Map<String, Any?>,
    sections: List<Pair<String, List<Map<String, Any?>>>>,
    maxBytes: Int? = MAX_OUTPUT_BYTES,
    minBytes: Int = MIN_PART_BYTES,
): List<String> {
    fun render(head: Map<String, Any?>, bodies: List<List<Map<String, Any?>>>): String =
        Json.stringify(head + sections.mapIndexed { index, (key, _) -> key to bodies[index] }) + "\n"

    val whole = render(header, sections.map { it.second })
    if (maxBytes == null || utf8Size(whole) <= maxBytes) return listOf(whole)
    val none = sections.map { emptyList<Map<String, Any?>>() }
    val reserve = header + ("part" to linkedMapOf("index" to PART_DIGITS, "count" to PART_DIGITS))
    val base = utf8Size(render(reserve, none)) + 4 * sections.size
    val pieceLimit = maxOf(1, minOf(maxBytes - base - 64, maxBytes - minOf(minBytes, maxBytes) - 64))
    val parts = ArrayList<List<List<Map<String, Any?>>>>()
    var current = sections.map { ArrayList<Map<String, Any?>>() }
    var size = base
    sections.forEachIndexed { section, (_, items) ->
        for (item in items) {
            for (piece in if (utf8Size(itemText(item)) + 2 > pieceLimit) splitItem(item, pieceLimit) else listOf(item)) {
                val cost = utf8Size(itemText(piece)) + 2
                if (current.any { it.isNotEmpty() } && size + cost > maxBytes) {
                    parts.add(current)
                    current = sections.map { ArrayList() }
                    size = base
                }
                current[section].add(piece)
                size += cost
            }
        }
    }
    if (current.any { it.isNotEmpty() } || parts.isEmpty()) parts.add(current)
    return parts.mapIndexed { number, part ->
        render(header + ("part" to linkedMapOf("index" to number + 1, "count" to parts.size)), part)
    }
}

/** Write one file, or `<stem>_part01of03<suffix>` for each part; the paths in order. */
internal fun writeParts(path: Path, parts: List<String>): List<Path> {
    val name = path.fileName.toString()
    val dot = name.lastIndexOf('.')
    val width = maxOf(2, parts.size.toString().length)
    fun digits(n: Int) = n.toString().padStart(width, '0')
    return parts.mapIndexed { index, content ->
        val target = if (parts.size == 1) path else {
            path.resolveSibling("${name.take(dot)}_part${digits(index + 1)}of${digits(parts.size)}${name.drop(dot)}")
        }
        require(!Files.isSymbolicLink(target)) { "$target is a link. Remove it and try again." }
        Files.writeString(target, content)
    }
}

/** Explain a filetree or code graph written as parts; null when none of [groups] was split. */
internal fun writePartsPrompt(
    groups: List<Pair<String, List<Path>>>,
    outputDir: Path,
    folderName: String,
    timestamp: String,
    task: String? = null,
): Path? {
    if (groups.all { it.second.size < 2 }) return null
    val listing = groups.joinToString("\n\n") { (label, paths) ->
        "### $label (${paths.size} ${if (paths.size == 1) "file" else "files"})\n\n" +
            paths.withIndex().joinToString("\n") { (index, path) -> "${index + 1}. `${path.fileName}`" }
    }
    val target = outputDir.resolve("${folderName}_parts_prompt_$timestamp.md")
    return writeParts(target, listOf(loadPartsPrompt(listing, task))).single()
}

/** A sentence for each written file over the size limit (single-file output, or a very large manifest). */
fun oversizedMessages(paths: List<String>): List<String> = paths.mapNotNull { path ->
    val file = Path.of(path)
    val size = Files.size(file)
    if (size <= MAX_OUTPUT_BYTES) null else {
        "${file.fileName} is ${String.format(java.util.Locale.US, "%,d", size)} bytes, over the 19.9 MB that many chats accept."
    }
}
