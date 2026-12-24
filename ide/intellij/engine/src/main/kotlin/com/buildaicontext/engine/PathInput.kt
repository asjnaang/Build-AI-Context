package com.buildaicontext.engine

import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.Paths

/**
 * Split the Paths input the way the CLI does (scanner.expand_explicit_path_inputs).
 * Line breaks, commas and semicolons always separate paths. Spaces separate them too,
 * except inside the longest run of words that names an existing path, so a folder name
 * with a space stays whole and a missing word never swallows its neighbours.
 * Shared cases: ide/testdata/path-input-cases.json.
 */
fun splitPathInput(raw: String, root: String? = null): List<String> {
    val out = mutableListOf<String>()
    fun add(value: String) {
        val v = value.trim()
        if (v.isNotEmpty() && v !in out) out.add(v)
    }
    fun exists(candidate: String): Boolean {
        val expanded = if (candidate.startsWith("~/")) System.getProperty("user.home") + candidate.substring(1) else candidate
        return try {
            val path: Path = Paths.get(expanded)
            when {
                path.isAbsolute -> Files.exists(path)
                root != null -> Files.exists(Paths.get(root).resolve(path))
                else -> false
            }
        } catch (_: Exception) {
            false
        }
    }
    for (line in raw.split(Regex("\\r?\\n"))) {
        for (segment in line.split(Regex("[,;]+"))) {
            val words = segment.split(Regex("\\s+")).filter { it.isNotEmpty() }
            var start = 0
            while (start < words.size) {
                var end = start + 1
                for (stop in words.size downTo start + 2) {
                    if (exists(words.subList(start, stop).joinToString(" "))) {
                        end = stop
                        break
                    }
                }
                add(words.subList(start, end).joinToString(" "))
                start = end
            }
        }
    }
    return out
}

/** Folders the scan must force in when Include ignored paths is on: the saved setting plus the pasted Paths. */
fun forcedScanPaths(forceIgnored: Boolean, settingRaw: String, paths: List<String>, root: String? = null): List<String> {
    if (!forceIgnored) return emptyList()
    val out = splitPathInput(settingRaw, root).toMutableList()
    for (p in paths) if (p !in out) out.add(p)
    return out
}

/** One line for the panel when Paths entries match no file, or "" when every entry matched. */
fun unmatchedPathsNote(missing: List<String>, forceIgnored: Boolean): String {
    if (missing.isEmpty()) return ""
    val head = "${missing.size} ${if (missing.size == 1) "path" else "paths"} matched no files: ${missing.joinToString(", ")}."
    return if (forceIgnored) "$head Check that each path exists inside this workspace."
    else "$head Git-ignored folders need Include ignored paths."
}

/** [path] relative to [root] with "/" separators, or null when it is outside. */
fun pathInside(root: String, path: String): String? {
    val base = java.nio.file.Path.of(root).toAbsolutePath().normalize()
    val target = java.nio.file.Path.of(path).toAbsolutePath().normalize()
    if (!target.startsWith(base)) return null
    return base.relativize(target).joinToString("/") { it.toString() }.ifEmpty { "." }
}
