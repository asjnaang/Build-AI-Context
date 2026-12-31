package com.buildaicontext.engine

import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.Charset
import java.nio.charset.CodingErrorAction
import java.nio.charset.StandardCharsets
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.attribute.PosixFilePermission
import java.security.MessageDigest

fun detectCategory(filePath: String): String? {
    val policy = loadPolicy()
    val name = Path.of(filePath).fileName.toString()
    val suffix = suffixOf(name)
    if (name in policy.specialFilenames) {
        if (name == "Podfile" || name == ".swiftlint.yml") return "ios_apple"
        if (name in setOf(
                "AndroidManifest.xml",
                "gradle.properties",
                "settings.gradle",
                "settings.gradle.kts",
                "build.gradle",
                "build.gradle.kts",
            )
        ) {
            return "java_kotlin"
        }
        return "config_docs"
    }
    for ((category, extensions) in policy.categoryExtensions) {
        if (suffix in extensions) return category
    }
    // Reached only with the option to include secret-like files.
    return if (pathMatchesAnyPattern(name, policy.textSecretPatterns)) "config_docs" else null
}

fun splitLines(text: String): List<String> {
    if (text.isEmpty()) return emptyList()
    val lines = ArrayList<String>()
    val sb = StringBuilder()
    var i = 0
    while (i < text.length) {
        val c = text[i]
        val isCrLf = c == '\r' && i + 1 < text.length && text[i + 1] == '\n'
        val isBreak = isCrLf || c == '\n' || c == '\r' || c == '\u000B' || c == '\u000C' ||
            c == '\u001C' || c == '\u001D' || c == '\u001E' || c == '\u0085' ||
            c == '\u2028' || c == '\u2029'
        if (isBreak) {
            lines.add(sb.toString())
            sb.setLength(0)
            i += if (isCrLf) 2 else 1
        } else {
            sb.append(c)
            i++
        }
    }
    if (sb.isNotEmpty()) lines.add(sb.toString())
    return lines
}

fun sha256OfLines(lines: List<String>): String {
    val digest = MessageDigest.getInstance("SHA-256")
    digest.update(lines.joinToString("\n").toByteArray(StandardCharsets.UTF_8))
    return digest.digest().joinToString("") { b -> "%02x".format(b) }
}

fun sha256OfBytes(data: ByteArray): String {
    val digest = MessageDigest.getInstance("SHA-256").digest(data)
    return digest.joinToString("") { b -> "%02x".format(b) }
}

/** The folders skipped by their name, or by their name and what is around them. Paths are relative to [root]. */
private class SkippedFolders(private val root: Path, private val policy: EnginePolicy) {
    private val exact = policy.defaultExcludedDirs.filter { '*' !in it }.toSet()
    private val wild = policy.defaultExcludedDirs.filter { '*' in it }
    private val names = HashMap<String, Boolean>()
    private val junk = HashMap<String, Boolean>()
    private val within = HashMap<String, Boolean>()

    /** Whether [folder] or one above it is skipped. */
    fun holds(folder: String): Boolean = folder.isNotEmpty() && within.getOrPut(folder) {
        holds(parent(folder)) || isSkippedName(name(folder)) || isJunk(folder)
    }

    /** Whether [folder], or one above it but below [top], holds dependencies, build products or the like. */
    fun junkIn(folder: String, top: String = ""): Boolean =
        folder.length > top.length && (isJunk(folder) || junkIn(parent(folder), top))

    private fun isJunk(folder: String): Boolean = junk.getOrPut(folder) {
        val name = name(folder)
        val place = root.resolve(folder)
        val rules = policy.excludedDirsWhen[name]
        when {
            rules == null -> name != GENERATED_FILES_DIR && isSkippedName(name)
            place.parent.fileName?.toString() in rules["in"].orEmpty() -> true
            rules["holds"].orEmpty().any { Files.exists(place.resolve(it)) } -> true
            else -> rules["beside"]?.let { patterns -> hasFile(place.parent, patterns) } ?: false
        }
    }

    private fun hasFile(folder: Path, patterns: List<String>): Boolean = Files.newDirectoryStream(folder).use { entries ->
        entries.any { pathMatchesAnyPattern(it.fileName.toString(), patterns) && !Files.isDirectory(it) }
    }

    private fun isSkippedName(name: String): Boolean =
        name in exact || names.getOrPut(name) { pathMatchesAnyPattern(name, wild) }

    private fun parent(folder: String) = folder.substringBeforeLast('/', "")

    private fun name(folder: String) = folder.substringAfterLast('/')
}

/**
 * Whether the file [rel] is listed or lies in a listed folder, and is no junk in it.
 * Junk that is listed itself comes in whole.
 */
private fun isForced(rel: String, forced: List<String>, folders: SkippedFolders, policy: EnginePolicy): Boolean {
    val folder = rel.substringBeforeLast('/', "")
    return forced.any { want ->
        val top = if (want == ".") "" else want
        when {
            rel == want -> true
            top.isNotEmpty() && !rel.startsWith("$top/") -> false
            folders.junkIn(top) -> true
            else -> !folders.junkIn(folder, top) && !pathMatchesAnyPattern(rel, policy.extraExcludedPatterns)
        }
    }
}

fun scan(workspace: String, options: ScanOptions = ScanOptions()): Catalog {
    val policy = loadPolicy()
    val root = Path.of(workspace).toAbsolutePath().normalize()
    val walked = walkFiles(root)
    val folders = SkippedFolders(root, policy)
    val gitignore = loadGitignores(root, walked, folders)
    val forcedPaths = normalizeSelectionPaths(options.forceIgnoredPaths, root.toString())
    val excludedFormats = options.excludeFormats.flatMap { it.split(',', ';', ' ', '\n', '\r') }
        .mapNotNull { raw ->
            val value = raw.trim().lowercase()
            when {
                value.isEmpty() -> null
                value.startsWith("*.") -> value.drop(1)
                value.startsWith(".") -> value
                else -> ".$value"
            }
        }.toSet()
    val files = ArrayList<SourceFile>()
    val skipped = LinkedHashMap<String, Int>()
    fun bump(reason: String) {
        skipped[reason] = (skipped[reason] ?: 0) + 1
    }

    for (abs in walked) {
        if (options.isCanceled()) throw EngineCanceled()
        val rel = posixRel(root, abs)
        val suffix = suffixOf(abs.fileName.toString())
        if (suffix in excludedFormats) {
            bump("excluded_format")
            continue
        }
        val forceThis = isForced(rel, forcedPaths, folders, policy) &&
            ".git" !in rel.split('/') &&
            (options.includeSecretFiles || !pathMatchesAnyPattern(rel, policy.defaultSecretPatterns))
        if (options.excludePaths.any { ex ->
                val want = ex.trim().trimEnd('/')
                want.isNotEmpty() && (rel == want || rel.startsWith("$want/"))
            }
        ) {
            bump("excluded_path")
            continue
        }
        if (folders.holds(rel.substringBeforeLast('/', "")) && !forceThis) {
            bump("default_excluded_dir")
            continue
        }
        if (shouldSkipByPrefix(rel, policy.defaultExcludedPrefixes) && !forceThis) {
            bump("default_excluded_prefix")
            continue
        }
        if (gitignore.ignores(rel) && !forceThis) {
            bump(".gitignore")
            continue
        }
        if (pathMatchesAnyPattern(rel, policy.extraExcludedPatterns) && !forceThis) {
            bump("extra_excluded_pattern")
            continue
        }
        if (!options.includeSecretFiles && pathMatchesAnyPattern(rel, policy.defaultSecretPatterns)) {
            bump("secret_like_file")
            continue
        }
        val forceFormat = options.forceIncludeFormats.any {
            val ext = it.trim().lowercase().removePrefix("*").let { e -> if (e.startsWith(".")) e else ".$e" }
            ext == suffix
        }
        var category = detectCategory(abs.toString())
        if (category == null && !forceFormat) {
            bump("unsupported_type")
            continue
        }
        // A link's name says nothing about its target, which may be private or outside the project.
        // A target inside the project is scanned under its own path and rules.
        if (Files.isSymbolicLink(abs)) {
            bump("symbolic_link")
            continue
        }
        if (category == null) category = "config_docs"
        val snapshotBytes = try {
            Files.readAllBytes(abs)
        } catch (_: Exception) {
            bump("read_error")
            continue
        }
        val binaryFormat = isBinaryFormat(rel)
        val nulByte = snapshotBytes.take(4096).any { it == 0.toByte() } ||
            (forceFormat && suffix == ".sqlite3")
        if (nulByte && !binaryFormat && !forceFormat) {
            bump("binary")
            continue
        }
        val binary = binaryFormat || nulByte
        val lines = if (binary) base64Lines(snapshotBytes) else decodeTextLines(snapshotBytes)
        val mode = try {
            val permissions = Files.getPosixFilePermissions(abs)
            PosixFilePermission.entries.foldIndexed(0) { index, bits, permission ->
                if (permission in permissions) bits or (1 shl (8 - index)) else bits
            }
        } catch (_: UnsupportedOperationException) {
            420
        } catch (_: java.io.IOException) {
            bump("read_error")
            continue
        }
        files.add(
            SourceFile(
                absPath = abs.toAbsolutePath().normalize().toString(),
                relPath = rel,
                category = category,
                lineCount = lines.size,
                sizeBytes = snapshotBytes.size.toLong(),
                sha256 = sha256OfBytes(snapshotBytes),
                lines = lines,
                snapshotBytes = snapshotBytes,
                mode = mode,
                encoding = if (binary) "base64" else "text",
            ),
        )
    }
    files.sortWith { a, b -> a.relPath.compareTo(b.relPath) }
    val orderedSkipped = skipped.toSortedMap()
    return Catalog(workspace = root.toString(), files = files, skipped = orderedSkipped)
}

internal fun posixRel(root: Path, abs: Path): String {
    return root.relativize(abs).toString().replace('\\', '/')
}

internal fun suffixOf(name: String): String {
    val i = name.lastIndexOf('.')
    if (i <= 0) return ""
    return name.substring(i).lowercase()
}

private fun shouldSkipByPrefix(relPath: String, prefixes: List<String>): Boolean {
    return prefixes.any { relPath.startsWith(it) }
}

private fun decodeTextLines(bytes: ByteArray): List<String> {
    val tries = listOf(StandardCharsets.UTF_8, Charset.forName("ISO-8859-1"))
    for (cs in tries) {
        try {
            val decoder = cs.newDecoder().onMalformedInput(CodingErrorAction.REPORT)
            val text = decoder.decode(ByteBuffer.wrap(bytes)).toString()
            return splitLines(text)
        } catch (_: CharacterCodingException) {
            continue
        }
    }
    return splitLines(String(bytes, StandardCharsets.UTF_8))
}

private fun walkFiles(root: Path): List<Path> {
    val out = ArrayList<Path>()
    Files.walk(root).use { stream ->
        stream.filter { Files.isRegularFile(it) }.forEach { out.add(it) }
    }
    return out
}

private fun loadGitignores(root: Path, walked: List<Path>, skipped: SkippedFolders): GitIgnoreReadings {
    val folders = sortedSetOf("")
    for (path in walked) {
        val rel = posixRel(root, path)
        val folder = when {
            path.fileName.toString() == ".gitignore" || path.fileName.toString() == ".git" -> rel.substringBeforeLast('/', "")
            rel.endsWith("/.git/HEAD") -> rel.removeSuffix("/.git/HEAD")
            else -> continue
        }
        if (!skipped.holds(folder)) folders.add(folder)
    }
    val readings = letterCaseReadings(root)
    val (prefix, above) = rulesAbove(root, readings)
    val own = folders.associate { listOf(prefix, it).filter(String::isNotEmpty).joinToString("/") to ignoreRules(root.resolve(it)) }
    return GitIgnoreReadings(treesOf(above + own, readings), prefix, (above + own).values.none { it.any(::hasCapital) })
}

private fun treesOf(rules: Map<String, List<String>>, readings: List<Boolean>): List<GitIgnoreTree> =
    readings.map { anyCase -> GitIgnoreTree(rules.mapValues { (_, texts) -> texts.map { GitIgnore(it, anyCase) } }) }

/** The rules a folder adds: the text of a repository's `info/exclude`, then of its `.gitignore`, which wins. */
private fun ignoreRules(folder: Path): List<String> =
    listOfNotNull(gitDir(folder)?.resolve("info/exclude"), folder.resolve(".gitignore")).mapNotNull { file ->
        // Bytes that are not UTF-8 must not switch the other rules off.
        try {
            if (Files.isRegularFile(file)) String(Files.readAllBytes(file), StandardCharsets.UTF_8) else null
        } catch (_: java.io.IOException) {
            null
        }
    }

/** The folder git keeps a repository's shared files in. Worktrees and submodules have a `.git` file that names theirs. */
private fun gitDir(folder: Path): Path? {
    val git = folder.resolve(".git")
    if (Files.isDirectory(git)) return git
    if (!Files.isRegularFile(git)) return null
    return try {
        val text = Files.readString(git)
        if (!text.startsWith("gitdir:")) return null
        val dir = folder.resolve(text.removePrefix("gitdir:").trim())
        val common = dir.resolve("commondir")
        if (Files.isRegularFile(common)) dir.resolve(Files.readString(common).trim()) else dir
    } catch (_: java.io.IOException) {
        null
    } catch (_: java.nio.file.InvalidPathException) {
        null
    }
}

/**
 * The way from the top of the repository to the scanned folder, and the rules between them, by folder. Nothing when it
 * is the top or in no repository, or when these rules hide the folder itself: whoever scans an ignored folder wants
 * what is in it.
 */
private fun rulesAbove(folder: Path, readings: List<Boolean>): Pair<String, Map<String, List<String>>> {
    val none = "" to emptyMap<String, List<String>>()
    val root = try {
        folder.toRealPath()
    } catch (_: java.io.IOException) {
        return none
    }
    if (Files.exists(root.resolve(".git"))) return none
    val top = generateSequence(root.parent) { it.parent }.firstOrNull { Files.exists(it.resolve(".git")) } ?: return none
    val prefix = posixRel(top, root)
    val parts = prefix.split('/')
    val rules = parts.indices.map { parts.take(it).joinToString("/") }.associateWith { ignoreRules(top.resolve(it)) }
    val above = GitIgnoreReadings(treesOf(rules, readings))
    return if (above.surelyIgnores("$prefix/") || above.hidesAllIn(prefix)) none else prefix to rules
}
