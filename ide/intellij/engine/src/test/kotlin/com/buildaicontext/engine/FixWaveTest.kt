package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.assertThrows
import org.junit.jupiter.api.io.TempDir
import java.nio.file.Files
import java.nio.file.Path

class FixWaveTest {
    @Test
    fun checkedOversizedFileIsWrittenWhenSkipDisabled(@TempDir dir: Path) {
        Files.writeString(dir.resolve("small.py"), "print(1)\n")
        Files.writeString(dir.resolve("big.py"), (1..3000).joinToString("\n") { "x" } + "\n")
        val catalog = scan(dir.toString(), ScanOptions(includeSecretFiles = false))
        val big = catalog.files.first { it.relPath == "big.py" }
        val out = Files.createTempDirectory("baic-out-")
        val result = exportCatalog(
            catalog,
            Selection(listOf(big), select(catalog, Filters()).metadata),
            ExportOptions(
                outputDir = out.toString(),
                maxFileLines = 0,
                redact = false,
                projectOverview = false,
                updateGitignore = false,
                transport = "text",
            ),
        )
        val bundle = Files.readString(Path.of(result.bundlePaths[0]))
        assertTrue(bundle.contains("===== BEGIN FILE: big.py ====="))
        assertFalse(result.skippedDuringPack.any { it["reason"] == "large_file_exceeds_skip_threshold" })
    }

    @Test
    fun canceledExportDoesNotPatchGitignore(@TempDir dir: Path) {
        Files.writeString(dir.resolve("small.py"), "print(1)\n")
        val original = "*.pyc\nexported_sources*/\n"
        Files.writeString(dir.resolve(".gitignore"), original)
        val catalog = scan(dir.toString(), ScanOptions(includeSecretFiles = false))
        val selection = select(catalog, Filters())
        assertThrows<EngineCanceled> {
            exportCatalog(
                catalog,
                selection,
                ExportOptions(
                    maxFileLines = 3000,
                    redact = false,
                    projectOverview = false,
                    updateGitignore = true,
                    transport = "text",
                    isCanceled = { true },
                ),
            )
        }
        assertEquals(original, Files.readString(dir.resolve(".gitignore")))
    }

    @Test
    fun defaultExportWritesUnderGenFilesAndIgnoresThatFolder(@TempDir dir: Path) {
        Files.writeString(dir.resolve("small.py"), "print(1)\n")
        Files.writeString(
            dir.resolve(".gitignore"),
            "*.pyc\nexported_sources*/\n*_file_tree_*.txt\n*_code_graph_*.txt\n*_code_graph_*.json\n",
        )
        val catalog = scan(dir.toString(), ScanOptions(includeSecretFiles = false))
        val result = exportCatalog(
            catalog,
            select(catalog, Filters()),
            ExportOptions(
                maxFileLines = 3000,
                redact = false,
                projectOverview = false,
                updateGitignore = true,
                transport = "text",
            ),
        )
        val output = Path.of(result.outputDir)
        assertEquals(dir.resolve(".gen_files"), output.parent)
        assertTrue(output.fileName.toString().matches(Regex("exported_sources_${Regex.escape(dir.fileName.toString())}_\\d{8}T\\d{6}Z")))
        assertTrue(Files.exists(output.resolve("baic_prompt.md")))
        assertTrue(Files.exists(Path.of(result.bundlePaths[0])))
        assertFalse(Files.exists(dir.resolve(output.fileName)))
        val lines = Files.readString(dir.resolve(".gitignore")).lines()
        assertTrue(lines.contains("*.pyc"))
        assertEquals(1, lines.count { it == ".gen_files/**" })
        assertFalse(lines.contains("exported_sources*/"))
        assertFalse(lines.contains("*_file_tree_*.txt"))
        assertFalse(lines.contains("*_code_graph_*.txt"))
        assertFalse(lines.contains("*_code_graph_*.json"))

        val tree = Path.of(writeStandaloneFiletree(catalog, true).paths.single())
        val graph = Path.of(writeStandaloneGraph(catalog, "txt", true).paths.single())
        assertEquals(dir.resolve(".gen_files"), tree.parent)
        assertEquals(dir.resolve(".gen_files"), graph.parent)
        assertEquals(1, Files.readString(dir.resolve(".gitignore")).lines().count { it == ".gen_files/**" })
    }

    @Test
    fun relativeOutputDirResolvesUnderWorkspace(@TempDir dir: Path) {
        Files.writeString(dir.resolve("small.py"), "print(1)\n")
        val catalog = scan(dir.toString(), ScanOptions(includeSecretFiles = false))
        val result = exportCatalog(
            catalog,
            select(catalog, Filters()),
            ExportOptions(
                outputDir = "nested-out",
                maxFileLines = 3000,
                redact = false,
                projectOverview = false,
                updateGitignore = false,
                transport = "text",
            ),
        )
        assertEquals(dir.resolve("nested-out").toString(), result.outputDir)
        assertTrue(Files.isDirectory(dir.resolve("nested-out")))
    }

    @Test
    fun manifestSkipSecretLikeFilesFalseWhenIncludeSecretFiles(@TempDir dir: Path) {
        Files.writeString(dir.resolve("small.py"), "print(1)\n")
        Files.writeString(dir.resolve(".env"), "SECRET=1\n")
        val catalog = scan(dir.toString(), ScanOptions(includeSecretFiles = true))
        val result = exportCatalog(
            catalog,
            select(catalog, Filters()),
            ExportOptions(
                outputDir = Files.createTempDirectory("baic-out-").toString(),
                maxFileLines = 3000,
                redact = false,
                projectOverview = false,
                updateGitignore = false,
                includeSecretFiles = true,
                transport = "text",
            ),
        )
        val manifest = Files.readString(Path.of(result.manifestPath))
        assertTrue(manifest.contains("\"skip_secret_like_files\": false"))
    }

    @Test
    fun latin1EncodedFileIsReadable(@TempDir dir: Path) {
        Files.write(dir.resolve("latin.py"), byteArrayOf(0x23, 0x20, 0x63, 0x61, 0x66, 0xe9.toByte(), 0x0a))
        val catalog = scan(dir.toString(), ScanOptions(includeSecretFiles = false))
        val file = catalog.files.first { it.relPath == "latin.py" }
        assertEquals("# café", file.lines[0])
    }

    @Test
    fun explicitEmptyCategorySetSelectsZeroFiles() {
        val catalog = scan(smallPyWorkspace().toString(), ScanOptions(includeSecretFiles = false))
        val selection = select(catalog, Filters(categoriesConstrained = true))
        assertEquals(0, selection.files.size)
        assertEquals("composed", selection.metadata.selectionMode)
    }

    @Test
    fun uncheckingLastCategorySelectsZeroFiles() {
        val catalog = scan(smallPyWorkspace().toString(), ScanOptions(includeSecretFiles = false))
        val state = HostState()
        state.applyScan(catalog)
        val cats = catalog.files.map { it.category }.distinct()
        for (cat in cats) state.toggleCategory(cat)
        assertTrue(state.exportSelection().files.isEmpty())
    }
}
