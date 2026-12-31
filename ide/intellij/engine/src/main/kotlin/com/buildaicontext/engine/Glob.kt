package com.buildaicontext.engine

import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.TimeUnit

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

/** Ends the last name of every rule and path, so a rule cannot match a path through a folder above it. */
private const val END = "\u0001"

/**
 * Whether .gitignore rules match any letter case, as git reads them in this project. Both answers when there is no Git
 * repository or git does not say: a path then counts as ignored when either reading hides it.
 */
internal fun letterCaseReadings(root: Path): List<Boolean> {
    val both = listOf(false, true)
    // On a Mac without the developer tools, starting git opens an install window.
    if (generateSequence(root.toAbsolutePath()) { it.parent }.none { Files.exists(it.resolve(".git")) }) return both
    fun git(vararg words: String): Pair<Int, String>? = try {
        val process = ProcessBuilder("git", "-C", root.toString(), *words)
            .redirectError(ProcessBuilder.Redirect.DISCARD).start()
        process.outputStream.close()
        if (process.waitFor(10, TimeUnit.SECONDS)) {
            process.exitValue() to process.inputStream.bufferedReader().readText().trim()
        } else {
            process.destroyForcibly()
            null
        }
    } catch (_: java.io.IOException) {
        null
    }
    val answer = git("config", "--type=bool", "core.ignorecase")
    // 1: not set, so git tells case apart.
    if (git("rev-parse", "--git-dir")?.first != 0 || answer == null || answer.first !in 0..1) return both
    return listOf(answer.second == "true")
}

internal fun hasCapital(text: String): Boolean = text.any { it in 'A'..'Z' }

private fun lowerAscii(text: String): String =
    String(CharArray(text.length) { if (text[it] in 'A'..'Z') text[it] + 32 else text[it] })

private val TOKENS = Regex("\\\\.|\\[([!^]?\\]?[^\\]]*)]|[A-Z]+")
private val MEMBERS = Regex("(.-.)|[A-Z]")

/** The rule for a path in lower case. Git does not fold "\\A" and "[A]", so these match nothing. */
private fun anyCase(rule: String): String = TOKENS.replace(rule) { found ->
    val members = found.groups[1]?.value
    val text = when {
        members != null -> "[" + members.replace(MEMBERS) { m -> if (m.groups[1] != null) lowerAscii(m.value) else "\u0002" } + "]"
        found.value.startsWith("\\") -> if (found.value[1] in 'A'..'Z') "\u0002" else found.value
        else -> lowerAscii(found.value)
    }
    text
}

internal class GitIgnore(text: String, private val anyCase: Boolean = false) {
    /** With [nameOnly] the rule holds no slash, so only the last name of a path counts. */
    private class Rule(val negated: Boolean, val regex: Regex, val nameOnly: Boolean)

    private val rules: List<Rule> = text.removePrefix("\uFEFF").splitToSequence('\n', '\r')
        .flatMap { line -> if (anyCase) parseRule(anyCase(line)).ifEmpty { parseRule(line) } else parseRule(line) }
        .toList()

    /**
     * Whether these rules hide [relPath] itself, a folder when it ends with a slash, given what the rules of the
     * folders above decided. What an ignored folder holds is for [GitIgnoreTree].
     */
    fun ignores(relPath: String, above: Boolean = false): Boolean {
        val name = relPath.replace('\\', '/').removePrefix("./")
        val last = lastRule(if (name.endsWith("/")) "${name.dropLast(1)}$END/" else "$name$END") ?: return above
        return !last.negated
    }

    /** Whether a rule hides [inside], is not about [beside], and none after it says otherwise; null when none decides. */
    fun hidesOnly(inside: String, beside: String?): Boolean? {
        val (matches, about) = matcher("$inside$END") to beside?.let { matcher("$it$END") }
        val last = rules.lastOrNull { matches(it) && (it.negated || about == null || !about(it)) }
        return last?.let { !it.negated }
    }

    private fun matcher(path: String): (Rule) -> Boolean {
        val whole = if (anyCase) lowerAscii(path) else path
        val name = whole.substring(whole.lastIndexOf('/', whole.length - 2) + 1)
        return { it.regex.matches(if (it.nameOnly) name else whole) }
    }

    private fun lastRule(path: String): Rule? = rules.lastOrNull(matcher(path))

    private fun parseRule(raw: String): List<Rule> {
        // git drops spaces at the end, but no tabs.
        var line = raw.trimEnd(' ')
        if (line.length < raw.length && line.endsWith("\\")) line += " "
        if (line.isEmpty() || line.startsWith("#")) return emptyList()
        var negated = false
        if (line.startsWith("!")) {
            negated = true
            line = line.substring(1)
        }
        if (line == "/" || line == "/**/") return emptyList() // hides nothing
        if (line.startsWith("\\#") || line.startsWith("\\!")) {
            line = line.substring(1)
        }
        val dirOnly = line.endsWith("/")
        if (dirOnly) line = line.dropLast(1)
        val anchored = line.startsWith("/")
        if (anchored) line = line.drop(1)
        val hasSlash = line.contains("/")
        line = line.replace(Regex("(?<!\\\\)\\*{3,}"), "**")
        // In a rule with a slash, git lets "**" cross folders after a plain name too: "/logs**", "/logs**/a".
        val glued = Regex("([^*?\\[\\\\]*[^*?\\[\\\\/])\\*\\*(/.*)?").matchEntire(line)
        val names = if (glued == null || !(anchored || hasSlash)) {
            listOf(line)
        } else {
            val (start, rest) = glued.destructured
            if (rest.isEmpty()) listOf("$start*", "$start*/**") else listOf("$start*/**$rest", start + rest.drop(1))
        }
        val nameOnly = !anchored && !hasSlash
        // A trailing slash matches folders only.
        val suffix = if (dirOnly) "$END/$" else "$END/?$"
        // git accepts lines that can never match, such as "[z-a]" or "name\\".
        return names.mapNotNull { name ->
            val body = gitGlobBody(if (!nameOnly && (name == "**" || name.endsWith("/**"))) "$name/*" else name)
            try {
                body?.let { Rule(negated, (it + suffix).toRegex(), nameOnly) }
            } catch (_: java.util.regex.PatternSyntaxException) {
                null
            }
        }
    }

    /** The pattern as a regular expression, or null for one that can never match. */
    private fun gitGlobBody(pattern: String): String? {
        val sb = StringBuilder()
        var i = 0
        while (i < pattern.length) {
            when (val c = pattern[i]) {
                '*' -> {
                    if (pattern.startsWith("**/", i) && (i == 0 || pattern[i - 1] == '/')) {
                        sb.append("(?:.*/)?") // any number of whole folders: "**/s" is not "docs"
                        i += 3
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
 * The rules of a project by the folder they lie in, seen from the top of its repository ("" for that top).
 * A folder's list is in rising precedence: a repository's `info/exclude`, then its `.gitignore`.
 */
internal class GitIgnoreTree(private val files: Map<String, List<GitIgnore>>) {
    private val folders = HashMap<String, Boolean>()

    /** Whether git hides [relPath], a file, or a folder when it ends with a slash. */
    fun ignores(relPath: String): Boolean {
        val path = relPath.replace('\\', '/').removePrefix("./")
        // Nothing in an ignored folder is brought back by a rule of its own.
        val parent = path.trimEnd('/').substringBeforeLast('/', "")
        if (parent.isNotEmpty() && folders.getOrPut(parent) { ignores("$parent/") }) return true
        var ignored = false
        files[""]?.forEach { ignored = it.ignores(path, ignored) }
        var slash = path.indexOf('/')
        // The rules in a folder are about what it holds, not about the folder itself.
        while (slash >= 0 && slash < path.length - 1) {
            files[path.substring(0, slash)]?.forEach { ignored = it.ignores(path.substring(slash + 1), ignored) }
            slash = path.indexOf('/', slash + 1)
        }
        return ignored
    }

    // Whether rules about this folder hide everything in it ("out/*"), not rules for any folder ("*").
    fun hidesAllIn(folder: String): Boolean = UNLIKE_NAMES.all { name ->
        val parts = folder.split('/')
        // The nearest rules decide; those in the folder itself say nothing about what lies beside it.
        val hidden = parts.indices.reversed().map { it + 1 }.plus(0).firstNotNullOfOrNull { depth ->
            val inside = (parts.drop(depth) + name).joinToString("/")
            val beside = if (depth == parts.size) null else (parts.drop(depth).dropLast(1) + name).joinToString("/")
            files[parts.take(depth).joinToString("/")]?.reversed()?.firstNotNullOfOrNull { it.hidesOnly(inside, beside) }
        }
        hidden == true
    }
}

/**
 * The rules in each way git may read their letter case: a path is hidden when any reading hides it.
 * [prefix] leads from the top of the repository to the paths asked about. With [lower], no rule holds a capital, so
 * all readings agree on a path without one.
 */
internal class GitIgnoreReadings(
    private val trees: List<GitIgnoreTree>,
    prefix: String = "",
    private val lower: Boolean = false,
) {
    private val prefix = if (prefix.isEmpty()) "" else "$prefix/"

    fun ignores(relPath: String): Boolean {
        val path = prefix + relPath
        return if (lower && !hasCapital(path)) trees.first().ignores(path) else trees.any { it.ignores(path) }
    }

    fun surelyIgnores(relPath: String): Boolean = trees.all { it.ignores(prefix + relPath) }

    fun hidesAllIn(folder: String): Boolean = trees.all { it.hidesAllIn(prefix + folder) }
}

// Names with little in common: rules that hide every one hide a whole folder, not some names in it ("_*").
private val UNLIKE_NAMES = listOf("_", "a", "A", "0", "_a0")
