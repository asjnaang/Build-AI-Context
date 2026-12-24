package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.io.IOException
import java.nio.file.Files
import java.nio.file.Path

/** File links are never exported or written through. Cases are shared with the CLI and the TypeScript engine. */
class LinksTest {
    private val spec = Json.parse(Files.readString(testdataRoot().resolve("link-cases.json"))) as Map<*, *>

    @TempDir
    lateinit var base: Path

    private val root get() = base.resolve("project")
    private val outside get() = base.resolve("outside")

    private fun link(path: Path, target: String) {
        Files.createDirectories(path.parent)
        val made = try {
            Files.createSymbolicLink(path, Path.of(target))
            true
        } catch (_: IOException) {
            false
        }
        assumeTrue(made, "this system does not allow file links")
    }

    private fun build() {
        for ((dir, key) in listOf(root to "files", outside to "outside")) {
            Files.createDirectories(dir)
            for ((name, text) in spec[key] as Map<*, *>) Files.writeString(dir.resolve(name as String), text as String)
        }
        for ((name, target) in spec["links"] as Map<*, *>) {
            link(root.resolve(name as String), (target as String).replace("{outside}", outside.toString()))
        }
    }

    @Test
    fun linksAreNotExported() {
        build()
        val forced = (spec["force"] as List<*>).map { it as String }
        for (force in listOf(emptyList(), forced)) {
            val catalog = scan(root.toString(), ScanOptions(includeSecretFiles = false, forceIgnoredPaths = force))
            assertEquals(spec["exported"], catalog.files.map { it.relPath })
            assertEquals((spec["skipped_links"] as Number).toInt(), catalog.skipped["symbolic_link"])
        }
    }

    @Test
    fun aLinkedGitignoreIsNotWrittenThrough() {
        build()
        Files.delete(root.resolve(".gitignore"))
        link(root.resolve(".gitignore"), outside.resolve("rules").toString())
        updateGitignore(root.toString())
        assertEquals((spec["outside"] as Map<*, *>)["rules"], Files.readString(outside.resolve("rules")))
    }

    @Test
    fun aLinkedOutputFolderIsRefused() {
        build()
        val before = outside.toFile().list()!!.sorted()
        link(root.resolve(".gen_files"), outside.toString())
        val catalog = scan(root.toString(), ScanOptions())
        assertThrows(IllegalArgumentException::class.java) {
            exportCatalog(catalog, select(catalog, Filters()), ExportOptions())
        }
        assertEquals(before, outside.toFile().list()!!.sorted())
    }
}
