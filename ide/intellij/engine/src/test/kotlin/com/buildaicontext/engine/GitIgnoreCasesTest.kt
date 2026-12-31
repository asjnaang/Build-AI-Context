package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.nio.file.Files
import java.nio.file.Path

/** Cases are shared with the CLI and the Rust core. */
class GitIgnoreCasesTest {
    @Test
    fun sharedCases(@TempDir root: Path) {
        val spec = Json.parse(Files.readString(testdataRoot().resolve("gitignore-cases.json"))) as Map<*, *>
        for ((number, case) in (spec["cases"] as List<*>).map { it as Map<*, *> }.withIndex()) {
            val dir = Files.createDirectories(root.resolve("case$number"))
            val files = (case["files"] as Map<*, *>).entries.associate { it.key as String to it.value as String }
            for ((name, body) in files) {
                Files.createDirectories(dir.resolve(name).parent)
                Files.writeString(dir.resolve(name), body.ifEmpty { "x\n" })
            }
            val scanned = case["root"] as String? ?: ""
            val wanted = files.keys.filter { it.endsWith(".txt") } - (case["ignored"] as List<*>).map { it as String }.toSet()
            (case["ignorecase"] as Boolean?)?.let { anyCase ->
                for (words in listOf(listOf("init", "-q"), listOf("config", "core.ignorecase", "$anyCase"))) {
                    assertEquals(0, ProcessBuilder(listOf("git", "-C", "$dir") + words).start().waitFor())
                }
            }
            fun list(key: String) = (case[key] as List<*>?).orEmpty().map { it as String }
            val options = ScanOptions(
                forceIgnoredPaths = list("force"), excludePaths = list("exclude"), excludeFormats = list("exclude_formats"),
            )
            val found = scan(dir.resolve(scanned).toString(), options).files.map { it.relPath }.filter { it.endsWith(".txt") }
            assertEquals(wanted.map { it.removePrefix(scanned).removePrefix("/") }.sorted(), found.sorted(), case["name"] as String)
        }
    }
}
