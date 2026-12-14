package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.nio.file.Files
import java.nio.file.Path

class GoldenTest {
    @Test
    fun filetreeMatchesGolden() {
        val catalog = scan(smallPyWorkspace().toString(), ScanOptions(includeSecretFiles = false))
        val actual = generateFiletree(catalog.files, catalog.workspace)
        val expected = Files.readString(smallPyGolden().resolve("filetree.txt"))
        assertEquals(expected, actual)
    }

    @Test
    fun graphTxtMatchesGolden() {
        val catalog = scan(smallPyWorkspace().toString(), ScanOptions(includeSecretFiles = false))
        val actual = generateGraph(catalog.files, catalog.workspace, "txt")
        val expected = Files.readString(smallPyGolden().resolve("graph.txt"))
        assertEquals(expected, actual)
    }

    @Test
    fun exportBundleBodyMatchesGolden(@TempDir dir: Path) {
        val catalog = scan(smallPyWorkspace().toString(), ScanOptions(includeSecretFiles = false))
        val selection = select(catalog, Filters())
        val result = exportCatalog(
            catalog,
            selection,
            ExportOptions(
                outputDir = dir.toString(),
                maxFileLines = 3000,
                redact = false,
                projectOverview = false,
                updateGitignore = false,
                transport = "text",
            ),
        )
        val bundle = Files.readString(Path.of(result.bundlePaths[0]))
        val expected = Files.readString(smallPyGolden().resolve("bundle.txt"))
        assertEquals(expected, normalizeExport(bundle, catalog.workspace))
    }

    @Test
    fun absoluteIgnoredPathExportMatchesPythonCliGolden(@TempDir dir: Path) {
        val workspace = forcedPathsWorkspace()
        val alpha = workspace.resolve("outputs/alpha").toAbsolutePath().normalize().toString()
        val beta = workspace.resolve("outputs/beta").toAbsolutePath().normalize().toString()
        val catalog = scan(
            workspace.toString(),
            ScanOptions(includeSecretFiles = false, forceIgnoredPaths = listOf(alpha, beta)),
        )
        val baseSelection = select(catalog, Filters())
        val selection = baseSelection.copy(
            metadata = baseSelection.metadata.copy(
                selectionMode = "all",
                selectedPaths = listOf("outputs/alpha", "outputs/beta"),
                excludedPaths = emptyList(),
                excludedFormats = emptyList(),
            ),
        )
        val result = exportCatalog(
            catalog,
            selection,
            ExportOptions(
                outputDir = dir.toString(),
                maxFileLines = 3000,
                redact = false,
                projectOverview = false,
                updateGitignore = false,
                transport = "text",
            ),
        )

        assertEquals(
            Files.readString(forcedPathsGolden().resolve("bundle.txt")),
            normalizeExport(Files.readString(Path.of(result.bundlePaths[0])), catalog.workspace),
        )
        assertEquals(
            Files.readString(forcedPathsGolden().resolve("manifest.json")),
            normalizeExport(Files.readString(Path.of(result.manifestPath)), catalog.workspace),
        )
        assertEquals(
            Files.readString(forcedPathsGolden().resolve("prompt.md")),
            normalizeExport(Files.readString(Path.of(result.promptPath)), catalog.workspace),
        )
    }

    @Test
    fun binaryFormatsUnderIncludePolicyMatchPythonCliGolden(@TempDir dir: Path) = assertBinaryGolden(dir, "include")

    @Test
    fun binaryFormatsUnderCompressedOnlyPolicyMatchPythonCliGolden(@TempDir dir: Path) = assertBinaryGolden(dir, "compressed-only")

    private fun assertBinaryGolden(dir: Path, binaryPolicy: String) {
        val workspace = testdataRoot().resolve("workspaces/binary-formats")
        val golden = testdataRoot().resolve("golden/binary-formats")
        val catalog = scan(workspace.toString(), ScanOptions(includeSecretFiles = false))
        val base = select(catalog, Filters())
        val selection = base.copy(
            metadata = base.metadata.copy(selectionMode = "all", excludedPaths = emptyList(), excludedFormats = emptyList()),
        )
        val result = exportCatalog(
            catalog,
            selection,
            ExportOptions(
                outputDir = dir.toString(),
                maxFileLines = 3000,
                redact = false,
                projectOverview = false,
                updateGitignore = false,
                transport = "text",
                binaryPolicy = binaryPolicy,
            ),
        )
        assertEquals(
            Files.readString(golden.resolve("$binaryPolicy-manifest.json")),
            normalizeExport(Files.readString(Path.of(result.manifestPath)), catalog.workspace),
        )
        assertEquals(
            Files.readString(golden.resolve("$binaryPolicy-bundle.txt")),
            normalizeExport(Files.readString(Path.of(result.bundlePaths[0])), catalog.workspace),
        )
    }
}
