package com.buildaicontext.engine

internal fun pathMatchesAnyPattern(relPath: String, patterns: List<String>): Boolean {
    val name = relPath.substringAfterLast('/')
    return patterns.any { pattern -> fnmatch(relPath, pattern) || fnmatch(name, pattern) }
}

internal fun fnmatch(name: String, pattern: String): Boolean {
    return globToRegex(pattern, starMatchesSlash = true).matches(name)
}

internal fun globToRegex(pattern: String, starMatchesSlash: Boolean): Regex {
    val sb = StringBuilder("^")
    var i = 0
    while (i < pattern.length) {
        when (val c = pattern[i]) {
            '*' -> sb.append(if (starMatchesSlash) ".*" else "[^/]*")
            '?' -> sb.append(if (starMatchesSlash) "." else "[^/]")
            '[' -> {
                val end = pattern.indexOf(']', i + 1)
                if (end < 0) {
                    sb.append("\\[")
                } else {
                    sb.append(pattern.substring(i, end + 1))
                    i = end
                }
            }
            else -> {
                if (c in ".$^|{}()+\\") sb.append('\\')
                sb.append(c)
            }
        }
        i++
    }
    sb.append('$')
    return sb.toString().toRegex()
}

internal class GitIgnore(text: String) {
    private data class Rule(val negated: Boolean, val regex: Regex)

    private val rules: List<Rule> = text.removePrefix("\uFEFF").splitToSequence('\n', '\r')
        .map { it.trimEnd() }
        .mapNotNull { parseRule(it) }
        .toList()

    /** Whether these rules hide [relPath], given what the rules of the folders above decided. */
    fun ignores(relPath: String, above: Boolean = false): Boolean {
        val path = relPath.replace('\\', '/').removePrefix("./")
        var ignored = above
        for (rule in rules) {
            if (rule.regex.matches(path)) ignored = !rule.negated
        }
        return ignored
    }

    private fun parseRule(raw: String): Rule? {
        var line = raw.trim()
        if (line.isEmpty() || line.startsWith("#")) return null
        var negated = false
        if (line.startsWith("!")) {
            negated = true
            line = line.substring(1)
        }
        if (line == "/" || line == "/**/") return null // hides nothing
        if (line.startsWith("\\#") || line.startsWith("\\!")) {
            line = line.substring(1)
        }
        val dirOnly = line.endsWith("/")
        if (dirOnly) line = line.dropLast(1)
        val anchored = line.startsWith("/")
        if (anchored) line = line.drop(1)
        val hasSlash = line.contains("/")
        val body = gitGlobBody(line) ?: return null
        val prefix = if (anchored || hasSlash) "^" else "^(?:.*/)?"
        // Git ignores everything beneath a matched directory, with or without a trailing slash.
        val suffix = "(?:/.*)?$"
        // git accepts lines that can never match, such as "[z-a]" or "name\\".
        return try {
            Rule(negated, (prefix + body + suffix).toRegex())
        } catch (_: java.util.regex.PatternSyntaxException) {
            null
        }
    }

    /** The pattern as a regular expression, or null for one that can never match. */
    private fun gitGlobBody(pattern: String): String? {
        val sb = StringBuilder()
        var i = 0
        while (i < pattern.length) {
            when (val c = pattern[i]) {
                '*' -> {
                    if (i + 1 < pattern.length && pattern[i + 1] == '*') {
                        sb.append(".*")
                        i += 2
                        if (i < pattern.length && pattern[i] == '/') {
                            sb.append("(?:/)?")
                            i++
                        }
                        continue
                    }
                    sb.append("[^/]*")
                }
                '?' -> sb.append("[^/]")
                '\\' -> {
                    val next = pattern.getOrNull(++i) ?: return null
                    sb.append(Regex.escape(next.toString()))
                }
                '[' -> {
                    val negated = pattern.getOrNull(i + 1) in setOf('!', '^')
                    val start = i + if (negated) 2 else 1
                    val end = pattern.indexOf(']', start + 1)
                    if (end < 0) return null
                    sb.append(if (negated) "[^/" else "[")
                    for (member in pattern.substring(start, end)) {
                        if (member in "\\[]&^") sb.append('\\')
                        sb.append(member)
                    }
                    sb.append(']')
                    i = end
                }
                else -> {
                    if (c in ".$^|{}()+\\[]") sb.append('\\')
                    sb.append(c)
                }
            }
            i++
        }
        return sb.toString()
    }
}

/**
 * The rules of a project by the folder they lie in ("" for the root), and those of the folders above it.
 * A folder's list is in rising precedence: a repository's `info/exclude`, then its `.gitignore`.
 */
internal class GitIgnoreTree(private val files: Map<String, List<GitIgnore>>, private val above: RulesAbove? = null) {
    fun ignores(relPath: String): Boolean {
        val path = relPath.replace('\\', '/').removePrefix("./")
        var ignored = above?.ignores(path) ?: false
        files[""]?.forEach { ignored = it.ignores(path, ignored) }
        var slash = path.indexOf('/')
        while (slash >= 0) {
            files[path.substring(0, slash)]?.forEach { ignored = it.ignores(path.substring(slash + 1), ignored) }
            slash = path.indexOf('/', slash + 1)
        }
        return ignored
    }
}

/** The rules between the top of a repository and the scanned folder, which is [prefix] seen from that top. */
internal class RulesAbove(private val tree: GitIgnoreTree, private val prefix: String) {
    fun ignores(relPath: String): Boolean = tree.ignores("$prefix/$relPath")
}
