package com.buildaicontext.engine

import java.nio.file.Path
import java.util.Locale

private val GRAPHABLE = setOf(
    ".py", ".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".java", ".kt", ".kts", ".swift", ".dart",
)
private val SKIP_DUNDER = Regex("^__\\w+__$")
private val JS_INDEX = listOf("index.ts", "index.tsx", "index.js", "index.jsx", "index.mjs", "index.cjs")
private val JS_SUFFIXES = listOf(".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs")

private data class Symbol(val kind: String, val name: String, val line: Int? = null)

private data class FileFacts(
    val path: String,
    val symbols: List<Symbol>,
    val imports: List<String>,
    val engine: String,
    val error: String? = null,
)

private fun unique(values: List<String>): List<String> {
    val seen = HashSet<String>()
    val out = ArrayList<String>()
    for (value in values) {
        if (value.isNotEmpty() && seen.add(value)) out.add(value)
    }
    return out
}

private fun dedupeSymbols(symbols: List<Symbol>): List<Symbol> {
    val seen = HashSet<String>()
    val out = ArrayList<Symbol>()
    for (s in symbols) {
        val key = "${s.kind}:${s.name}"
        if (seen.add(key)) out.add(s)
    }
    return out
}

private fun keepFuncName(name: String): Boolean {
    if (name == "__init__") return true
    return !SKIP_DUNDER.matches(name)
}

private fun lineAt(text: String, index: Int): Int {
    return text.substring(0, index).count { it == '\n' } + 1
}

private fun extractPython(path: String, text: String): FileFacts {
    val symbols = ArrayList<Symbol>()
    val imports = ArrayList<String>()
    val lines = text.split('\n')
    var i = 0
    while (i < lines.size) {
        val raw = lines[i]
        val indent = raw.length - raw.trimStart().length
        if (indent != 0 || raw.trim().isEmpty() || raw.trimStart().startsWith("#")) {
            i += 1
            continue
        }
        val classMatch = Regex("^class\\s+(\\w+)").find(raw)
        val asyncFn = Regex("^async\\s+def\\s+(\\w+)").find(raw)
        val fnMatch = Regex("^def\\s+(\\w+)").find(raw)
        val importMatch = Regex("^import\\s+(.+)$").find(raw)
        val fromMatch = Regex("^from\\s+(\\S+)\\s+import\\b").find(raw)
        if (classMatch != null) {
            val className = classMatch.groupValues[1]
            symbols.add(Symbol("class", className, i + 1))
            i += 1
            while (i < lines.size) {
                val child = lines[i]
                if (child.trim().isEmpty()) {
                    i += 1
                    continue
                }
                val childIndent = child.length - child.trimStart().length
                if (childIndent <= indent) break
                val method = Regex("^(?:async\\s+)?def\\s+(\\w+)").find(child.trim())
                if (method != null && childIndent > indent && keepFuncName(method.groupValues[1])) {
                    symbols.add(Symbol("method", "$className.${method.groupValues[1]}", i + 1))
                }
                i += 1
            }
            continue
        }
        if (asyncFn != null || fnMatch != null) {
            val name = (asyncFn ?: fnMatch)!!.groupValues[1]
            if (keepFuncName(name)) symbols.add(Symbol("fn", name, i + 1))
            i += 1
            continue
        }
        if (importMatch != null) {
            for (part in importMatch.groupValues[1].split(',')) {
                val name = part.trim().split(Regex("\\s+as\\s+"))[0].trim()
                if (name.isNotEmpty() && name != "__future__") imports.add(name)
            }
            i += 1
            continue
        }
        if (fromMatch != null) {
            val spec = fromMatch.groupValues[1]
            if (spec != "__future__") imports.add(spec)
            i += 1
            continue
        }
        i += 1
    }
    return FileFacts(path, symbols, unique(imports), "ast")
}

private fun heuristicJsImports(text: String): List<String> {
    val found = ArrayList<String>()
    val fromRe = Regex("(?:import|export)\\s+(?:type\\s+)?(?:[^'\"\\n]+?\\s+from\\s+)?['\"]([^'\"]+)['\"]")
    val reqRe = Regex("require\\s*\\(\\s*['\"]([^'\"]+)['\"]\\s*\\)")
    found.addAll(fromRe.findAll(text).map { it.groupValues[1] })
    found.addAll(reqRe.findAll(text).map { it.groupValues[1] })
    return found
}

private fun heuristicJsSymbols(text: String): List<Symbol> {
    val symbols = ArrayList<Symbol>()
    fun add(re: Regex, kind: String) {
        for (m in re.findAll(text)) {
            symbols.add(Symbol(kind, m.groupValues[1], lineAt(text, m.range.first)))
        }
    }
    add(Regex("(?U)^[ \\t]*(?:export\\s+)?(?:default\\s+)?(?:async\\s+)?function\\s+((?:[^\\W\\d]|\\$)[\\w$]*)", RegexOption.MULTILINE), "fn")
    add(Regex("(?U)^[ \\t]*(?:export\\s+)?(?:default\\s+)?class\\s+((?:[^\\W\\d]|\\$)[\\w$]*)", RegexOption.MULTILINE), "class")
    add(
        Regex(
            "(?U)^[ \\t]*(?:export\\s+)?(?:const|let|var)\\s+((?:[^\\W\\d]|\\$)[\\w$]*)\\s*=\\s*(?:async\\s*)?(?:\\([^)]*\\)|(?:[^\\W\\d]|\\$)[\\w$]*)\\s*=>",
            RegexOption.MULTILINE,
        ),
        "fn",
    )
    add(Regex("(?U)^[ \\t]*(?:export\\s+)?interface\\s+((?:[^\\W\\d]|\\$)[\\w$]*)", RegexOption.MULTILINE), "interface")
    add(Regex("(?U)^[ \\t]*(?:export\\s+)?type\\s+((?:[^\\W\\d]|\\$)[\\w$]*)\\s*=", RegexOption.MULTILINE), "type")
    val functions = symbols.filter { it.kind == "fn" }.map { it.name to it.line }.toSet()
    for (m in JS_CONSTANT.findAll(text)) {
        val name = m.groupValues[1]
        val line = lineAt(text, m.range.first)
        if (name to line in functions) continue
        // The match ends with the `:` or `=` that the value pattern starts with.
        val isFunction = JS_FUNCTION_VALUE.matchAt(text, m.range.last) != null
        symbols.add(Symbol(if (isFunction) "fn" else "const", name, line))
    }
    return symbols
}

// `(?U)` lets a name hold letters outside ASCII, as in the other engines.
private val JS_CONSTANT = Regex(
    "(?mU)^[ \\t]*export[ \\t]+(?:declare[ \\t]+)?const[ \\t]+((?:[^\\W\\d]|\\$)[\\w$]*)\\s*[:=]",
)

/** What follows the name when the value is a function: a type, then `function` or parameters and an arrow. */
private val JS_FUNCTION_VALUE = Regex(
    "(?U)(?::[^=\\n]*(?:=>[^=\\n]*){0,20})?=\\s*(?:async\\b\\s*)?(?:function\\b|(?:<[^=()]*>\\s*)?" +
        "(?:\\([^()]*(?:\\([^()]*\\)[^()]*){0,20}\\)(?:\\s*:[^=\\n]*)?|(?:[^\\W\\d]|\\$)[\\w$]*)\\s*=>)",
)

private fun heuristicImportLines(text: String, pattern: Regex): List<String> {
    return pattern.findAll(text).map { it.groupValues[1].trimEnd(';') }.toList()
}

private const val KOTLIN_ANNOTATIONS = "(?:@[\\w.:]+(?:\\([^()]*\\))?\\s+)*"
private val KOTLIN_TYPE = Regex(
    "(?U)^$KOTLIN_ANNOTATIONS(?:(?:public|private|internal|protected|open|data|sealed|abstract|final|inner|value|inline" +
        "|annotation|companion|expect|actual|external|fun)\\s+)*(class|object|interface|enum\\s+class)\\s+([^\\W\\d][\\w]*)",
)

/** Type parameters and the receiver of an extension stand before the name. */
private val KOTLIN_FUNCTION = Regex(
    "(?U)^$KOTLIN_ANNOTATIONS(?:(?:public|private|internal|protected|override|suspend|open|abstract|final|inline|infix" +
        "|operator|tailrec|external|expect|actual)\\s+)*fun\\s+(?:[^()]*[.\\s>])?([^\\W\\d][\\w]*)\\s*\\(",
)

/** The kind and name of each symbol, for the cases shared with the other engines. */
internal fun kotlinOutline(text: String): List<Pair<String, String>> = heuristicKotlin(text).map { it.kind to it.name }

private fun heuristicKotlin(text: String): List<Symbol> {
    val symbols = ArrayList<Symbol>()
    val owners = KotlinOwners()
    text.split('\n').forEachIndexed { idx, raw ->
        val line = raw.trim()
        owners.startLine(line)
        val type = KOTLIN_TYPE.find(line)
        val function = if (type == null) KOTLIN_FUNCTION.find(line) else null
        if (type != null) {
            val name = type.groupValues[2]
            symbols.add(Symbol(if ("enum" in type.groupValues[1]) "enum" else type.groupValues[1], name, idx + 1))
            owners.declare(name)
        } else if (function != null) {
            val name = function.groupValues[1]
            val owner = owners.current
            symbols.add(if (owner != null) Symbol("method", "$owner.$name", idx + 1) else Symbol("fn", name, idx + 1))
        }
        owners.endLine(line)
    }
    return symbols
}

/** The type whose body a line lies in. A type without a body, such as an annotation class, owns nothing. */
private class KotlinOwners {
    private val open = ArrayDeque<Pair<String, Int>>()
    private var depth = 0

    /** Declared, and its body not open yet. */
    private var header: String? = null
    private var parens = 0
    private var goesOn = false

    val current: String? get() = open.lastOrNull()?.first

    fun startLine(line: String) {
        val headerLine = parens > 0 || goesOn || listOf("{", ":", "(", "where ").any { line.startsWith(it) }
        if (line.isNotEmpty() && !headerLine) header = null
    }

    fun declare(name: String) {
        header = name
        parens = 0
    }

    fun endLine(line: String) {
        for (char in line) {
            when (char) {
                '(' -> parens++
                ')' -> parens--
                '{' -> {
                    val name = header
                    if (name != null && parens <= 0) {
                        open.addLast(name to depth)
                        header = null
                    }
                    depth++
                }
                '}' -> {
                    depth--
                    if ((open.lastOrNull()?.second ?: -1) >= depth && open.isNotEmpty()) open.removeLast()
                }
            }
        }
        if (header == null) parens = 0
        goesOn = line.endsWith(",") || line.endsWith(":")
    }
}

private fun heuristicSwift(text: String): List<Symbol> {
    val symbols = ArrayList<Symbol>()
    var current: Pair<String, String>? = null
    text.split('\n').forEachIndexed { idx, raw ->
        val line = raw.trim()
        val typeMatch = Regex(
            "(?U)(?:(?:public|private|internal|open|final|fileprivate)\\s+)*(class|struct|enum|protocol|actor)\\s+([^\\W\\d][\\w]*)",
        ).find(line)
        if (typeMatch != null) {
            current = typeMatch.groupValues[1] to typeMatch.groupValues[2]
            symbols.add(Symbol(current!!.first, current!!.second, idx + 1))
            return@forEachIndexed
        }
        val fnMatch = Regex(
            "(?U)(?:(?:public|private|internal|open|override|static|mutating)\\s+)*func\\s+([^\\W\\d][\\w]*)\\s*\\(",
        ).find(line)
        if (fnMatch != null) {
            val name = fnMatch.groupValues[1]
            val cur = current
            if (cur != null && cur.first != "protocol") {
                symbols.add(Symbol("method", "${cur.second}.$name", idx + 1))
            } else {
                symbols.add(Symbol("fn", name, idx + 1))
            }
        }
    }
    return symbols
}

private fun heuristicJava(text: String): List<Symbol> {
    val symbols = ArrayList<Symbol>()
    var current: String? = null
    text.split('\n').forEachIndexed { idx, raw ->
        val line = raw.trim()
        val typeMatch = Regex(
            "(?U)(?:(?:public|private|protected|abstract|final|static)\\s+)*(class|interface|enum)\\s+([^\\W\\d][\\w]*)",
        ).find(line)
        if (typeMatch != null) {
            current = typeMatch.groupValues[2]
            symbols.add(Symbol(typeMatch.groupValues[1], current!!, idx + 1))
            return@forEachIndexed
        }
        val methodMatch = Regex(
            "(?U)(?:(?:public|private|protected|static|final|synchronized|abstract)\\s+)+(?:[\\w.<>,\\[\\]?]+\\s+)+([^\\W\\d][\\w]*)\\s*\\(",
        ).find(line)
        if (methodMatch != null && current != null && methodMatch.groupValues[1] !in setOf("if", "for", "while", "switch", current)) {
            symbols.add(Symbol("method", "$current.${methodMatch.groupValues[1]}", idx + 1))
        }
    }
    return symbols
}

private fun heuristicDart(text: String): List<Symbol> {
    val symbols = ArrayList<Symbol>()
    val classRe = Regex("(?U)^[ \\t]*(?:class|mixin)\\s+([^\\W\\d][\\w]*)", RegexOption.MULTILINE)
    for (m in classRe.findAll(text)) {
        symbols.add(Symbol("class", m.groupValues[1], lineAt(text, m.range.first)))
    }
    val fnRe = Regex("(?U)^[ \\t]*(?:[^\\W\\d][\\w<>,\\s?]*\\s+)?([^\\W\\d][\\w]*)\\s*\\([^;]*\\)\\s*(?:async\\s*)?\\{", RegexOption.MULTILINE)
    for (m in fnRe.findAll(text)) {
        val name = m.groupValues[1]
        if (name in setOf("if", "for", "while", "switch", "catch")) continue
        if (symbols.any { it.name == name && it.kind == "class" }) continue
        symbols.add(Symbol("fn", name, lineAt(text, m.range.first)))
    }
    return symbols
}

private fun extractHeuristic(path: String, suffix: String, text: String): FileFacts {
    var symbols: List<Symbol> = emptyList()
    var imports: List<String> = emptyList()
    if (suffix in listOf(".js", ".jsx", ".mjs", ".cjs", ".ts", ".tsx")) {
        imports = heuristicJsImports(text)
        symbols = heuristicJsSymbols(text)
    } else if (suffix in listOf(".kt", ".kts")) {
        imports = heuristicImportLines(text, Regex("^import\\s+([^\\s;]+)", RegexOption.MULTILINE))
        symbols = heuristicKotlin(text)
    } else if (suffix == ".swift") {
        imports = heuristicImportLines(text, Regex("(?U)^import\\s+([^\\W\\d][\\w.]*)", RegexOption.MULTILINE))
        symbols = heuristicSwift(text)
    } else if (suffix == ".java") {
        imports = heuristicImportLines(text, Regex("^import\\s+(?:static\\s+)?([^\\s;]+)", RegexOption.MULTILINE))
        symbols = heuristicJava(text)
    } else if (suffix == ".dart") {
        imports = heuristicImportLines(text, Regex("^import\\s+['\"]([^'\"]+)['\"]", RegexOption.MULTILINE))
        symbols = heuristicDart(text)
    }
    return FileFacts(path, dedupeSymbols(symbols), unique(imports), "heuristic")
}

/** The outline of a text as "kind name @line", for the cases shared with the other engines. */
internal fun outlineLines(suffix: String, text: String): List<String> =
    extractHeuristic("a$suffix", suffix, text).symbols.map { "${it.kind} ${it.name} @${it.line}" }

private fun extractFile(source: SourceFile): FileFacts {
    val suffix = suffixOf(Path.of(source.relPath).fileName.toString())
    val path = source.relPath
    val text = source.lines.joinToString("\n")
    return try {
        if (suffix == ".py") extractPython(path, text) else extractHeuristic(path, suffix, text)
    } catch (err: Exception) {
        FileFacts(path, emptyList(), emptyList(), "error", err.toString())
    }
}

private fun normalizeRel(path: String): String {
    val parts = ArrayList<String>()
    for (part in path.replace('\\', '/').split('/')) {
        if (part.isEmpty() || part == ".") continue
        if (part == "..") {
            if (parts.isNotEmpty()) parts.removeAt(parts.lastIndex)
            continue
        }
        parts.add(part)
    }
    return parts.joinToString("/")
}

private fun suffixesFor(fromPath: String): List<String> {
    val ext = suffixOf(Path.of(fromPath).fileName.toString())
    val families = mapOf(
        ".py" to listOf(".py"),
        ".js" to JS_SUFFIXES,
        ".jsx" to JS_SUFFIXES,
        ".mjs" to JS_SUFFIXES,
        ".cjs" to JS_SUFFIXES,
        ".ts" to JS_SUFFIXES,
        ".tsx" to JS_SUFFIXES,
        ".kt" to listOf(".kt", ".kts", ".java"),
        ".kts" to listOf(".kt", ".kts", ".java"),
        ".java" to listOf(".java", ".kt", ".kts"),
        ".swift" to listOf(".swift"),
        ".dart" to listOf(".dart"),
    )
    val preferred = families[ext] ?: emptyList()
    val fallback = listOf(".py") + JS_SUFFIXES + listOf(".kt", ".kts", ".swift", ".java", ".dart")
    val seen = HashSet<String>()
    val ordered = ArrayList<String>()
    for (suffix in preferred + fallback) {
        if (seen.add(suffix)) ordered.add(suffix)
    }
    return ordered
}

private fun matchExisting(candidate: String, pathSet: Set<String>, fromPath: String = ""): String? {
    val normalized = normalizeRel(candidate)
    if (normalized in pathSet) return normalized
    for (suffix in suffixesFor(fromPath)) {
        val withSuffix = normalizeRel(normalized + suffix)
        if (withSuffix in pathSet) return withSuffix
    }
    if (suffixOf(Path.of(fromPath).fileName.toString()) == ".py" || fromPath.isEmpty()) {
        val initPy = normalizeRel("$normalized/__init__.py")
        if (initPy in pathSet) return initPy
    }
    if (suffixOf(Path.of(fromPath).fileName.toString()) in JS_SUFFIXES || fromPath.isEmpty()) {
        for (index in JS_INDEX) {
            val indexed = normalizeRel("$normalized/$index")
            if (indexed in pathSet) return indexed
        }
    }
    return null
}

private fun dirnamePosix(fromPath: String): String {
    val i = fromPath.lastIndexOf('/')
    return if (i == -1) "" else fromPath.substring(0, i)
}

private fun resolveRelative(fromPath: String, spec: String, pathSet: Set<String>): String? {
    val origin = dirnamePosix(fromPath)
    if (spec.startsWith("./") || spec.startsWith("../")) {
        return matchExisting("$origin/$spec", pathSet, fromPath)
    }
    val stripped = spec.replace(Regex("^\\.+"), "")
    val dots = spec.length - stripped.length
    var dest = origin
    repeat(dots - 1) { dest = dirnamePosix(dest) }
    if (stripped.isNotEmpty()) {
        dest = if (dest.isNotEmpty()) "$dest/${stripped.replace('.', '/')}" else stripped.replace('.', '/')
    }
    return matchExisting(dest, pathSet, fromPath)
}

private fun resolvePathish(fromPath: String, spec: String, pathSet: Set<String>): String? {
    if (spec.startsWith("package:")) return null
    val origin = dirnamePosix(fromPath)
    val candidate = if (spec.startsWith("/")) spec.replace(Regex("^/+"), "") else "$origin/$spec"
    return matchExisting(candidate, pathSet, fromPath)
}

private fun resolveDotted(fromPath: String, spec: String, pathSet: Set<String>): String? {
    val cleaned = spec.replace(Regex("\\.\\*\$"), "").replace(Regex("\\.\$"), "")
    return matchExisting(cleaned.replace('.', '/'), pathSet, fromPath)
}

private fun resolveBasename(spec: String, pathSet: Set<String>): String? {
    val name = spec.substringAfterLast('.')
    val matches = pathSet.filter { p ->
        val base = Path.of(p).fileName.toString()
        val ext = suffixOf(base)
        val stem = if (ext.isEmpty()) base else base.removeSuffix(ext)
        stem == name
    }
    return if (matches.size == 1) matches[0] else null
}

fun resolveImport(fromPath: String, spec: String, pathSet: Set<String>): String? {
    if (spec.isEmpty() || spec == "__future__") return null
    if (spec.startsWith(".")) return resolveRelative(fromPath, spec, pathSet)
    if (spec.contains("/") || JS_SUFFIXES.any { spec.endsWith(it) } || Regex("\\.(dart|kt|swift|java)\$").containsMatchIn(spec)) {
        return resolvePathish(fromPath, spec, pathSet)
    }
    return resolveDotted(fromPath, spec, pathSet) ?: resolveBasename(spec, pathSet)
}

private fun pagerank(
    nodes: List<String>,
    edges: List<Pair<String, String>>,
    damping: Double = 0.85,
    rounds: Int = 20,
): Map<String, Double> {
    val uniqueNodes = nodes.distinct()
    if (uniqueNodes.isEmpty()) return emptyMap()
    val n = uniqueNodes.size
    val nodeSet = uniqueNodes.toSet()
    val incoming = LinkedHashMap<String, ArrayList<String>>()
    val outdeg = LinkedHashMap<String, Int>()
    for (node in uniqueNodes) {
        incoming[node] = ArrayList()
        outdeg[node] = 0
    }
    for ((src, dst) in edges) {
        if (src in nodeSet && dst in nodeSet && src != dst) {
            incoming[dst]!!.add(src)
            outdeg[src] = (outdeg[src] ?: 0) + 1
        }
    }
    var rank = uniqueNodes.associateWith { 1.0 / n }.toMutableMap()
    repeat(rounds) {
        val dangling = uniqueNodes.sumOf { node -> if (outdeg[node] == 0) rank[node]!! else 0.0 }
        val nxt = LinkedHashMap<String, Double>()
        for (node in uniqueNodes) {
            val inbound = incoming[node]!!.sumOf { src -> rank[src]!! / outdeg[src]!! }
            nxt[node] = (1.0 - damping) / n + damping * (inbound + dangling / n)
        }
        rank = nxt
    }
    return rank
}

private fun languageLabel(source: SourceFile): String {
    val suffix = suffixOf(Path.of(source.relPath).fileName.toString())
    val mapping = mapOf(
        ".py" to "python",
        ".ts" to "typescript",
        ".tsx" to "typescript",
        ".js" to "javascript",
        ".jsx" to "javascript",
        ".mjs" to "javascript",
        ".cjs" to "javascript",
        ".kt" to "kotlin",
        ".kts" to "kotlin",
        ".java" to "java",
        ".swift" to "swift",
        ".dart" to "dart",
    )
    return mapping[suffix] ?: suffix.removePrefix(".")
}

private fun formatEngines(engines: Set<String>): String {
    val ordered = listOf("ast", "tree-sitter", "heuristic").filter { it in engines }
    return if (ordered.isNotEmpty()) ordered.joinToString(", ") else "none"
}

private fun formatLanguages(counts: Map<String, Int>): String {
    val keys = counts.keys.sortedWith { a, b -> a.compareTo(b) }
    if (keys.isEmpty()) return "-"
    return keys.joinToString(", ") { name -> "$name=${counts[name]}" }
}

private fun formatSymbolLine(symbol: Symbol): String {
    return if (symbol.line != null) "${symbol.kind}: ${symbol.name} @${symbol.line},"
    else "${symbol.kind}: ${symbol.name},"
}

fun generateGraph(files: List<SourceFile>, root: String, outputFormat: String = "txt"): String =
    generateGraphParts(files, root, outputFormat, null).single()

/** The graph whole, or as parts that each fit [maxBytes]. */
internal fun generateGraphParts(files: List<SourceFile>, root: String, outputFormat: String, maxBytes: Int?): List<String> {
    val fmt = (outputFormat.ifBlank { "txt" }).trim().lowercase()
    if (fmt != "txt" && fmt != "json") throw IllegalArgumentException("output_format must be 'txt' or 'json'")
    val graphable = files.filter { suffixOf(Path.of(it.relPath).fileName.toString()) in GRAPHABLE }
    val skipped = files.size - graphable.size
    val facts = ArrayList<FileFacts>()
    val engines = HashSet<String>()
    val langCounts = LinkedHashMap<String, Int>()
    var parsed = 0
    for (source in graphable) {
        val item = extractFile(source)
        facts.add(item)
        val label = languageLabel(source)
        langCounts[label] = (langCounts[label] ?: 0) + 1
        if (item.error != null) continue
        parsed += 1
        engines.add(item.engine)
    }
    val pathSet = files.map { it.relPath }.toSet()
    val importRows = ArrayList<Triple<String, String, Boolean>>()
    for (item in facts.sortedWith { a, b -> a.path.compareTo(b.path) }) {
        for (raw in item.imports) {
            val resolved = resolveImport(item.path, raw, pathSet)
            importRows.add(Triple(item.path, resolved ?: raw, resolved != null))
        }
    }
    val ranks = pagerank(
        facts.map { it.path },
        importRows.filter { it.third }.map { it.first to it.second },
    )
    val catalogItems = facts.filter { it.symbols.isNotEmpty() }.sortedWith { a, b ->
        val rankCmp = (ranks[b.path] ?: 0.0).compareTo(ranks[a.path] ?: 0.0)
        if (rankCmp != 0) rankCmp else a.path.compareTo(b.path)
    }

    val rootName = Path.of(root).fileName.toString()
    if (fmt == "json") {
        val header = linkedMapOf<String, Any?>(
            "root" to rootName,
            "file_count" to files.size,
            "parsed" to parsed,
            "skipped" to skipped,
            "engine" to formatEngines(engines),
            "languages" to langCounts.keys.sortedWith { a, b -> a.compareTo(b) }.associateWith { langCounts[it] },
        )
        val catalog = catalogItems.map { item ->
                linkedMapOf<String, Any?>(
                    "path" to item.path,
                    "rank" to Math.round((ranks[item.path] ?: 0.0) * 1e6) / 1e6,
                    "symbols" to item.symbols.map { symbol ->
                        val row = linkedMapOf<String, Any?>("kind" to symbol.kind, "name" to symbol.name)
                        if (symbol.line != null) row["line"] = symbol.line
                        row
                    },
                )
            }
        val imports = importRows.map { (src, dest) -> linkedMapOf<String, Any?>("from" to src, "to" to dest) }
        return splitJson(header, listOf("catalog" to catalog, "imports" to imports), maxBytes)
    }

    val header = listOf(
        "root: $rootName",
        "file_count: ${files.size}",
        "parsed: $parsed",
        "skipped: $skipped",
        "engine: ${formatEngines(engines)}",
        "languages: ${formatLanguages(langCounts)}",
    )
    val catalog = catalogItems.map { item ->
        val rank = String.format(Locale.US, "%.4f", ranks[item.path] ?: 0.0)
        (listOf("${item.path}:", "  rank: $rank,") + item.symbols.map { "  ${formatSymbolLine(it)}" }).joinToString("\n")
    }
    val imports = importRows.map { (src, dest) -> "$src --> $dest," }
    return splitText(header, listOf(TextSection("catalog:", catalog), TextSection("imports:", imports)), maxBytes)
}
