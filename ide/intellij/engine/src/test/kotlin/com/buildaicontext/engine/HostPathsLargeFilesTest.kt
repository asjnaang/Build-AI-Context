package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import java.nio.file.Files

class HostPathsLargeFilesTest {
    @Test
    fun pathsBoxWithSpaceSeparatedAbsoluteIgnoredFoldersListsTheirFiles() {
        val ws = testdataRoot().resolve("workspaces/forced-paths").toAbsolutePath().normalize()
        val state = HostState()
        state.setPaths("${ws.resolve("outputs/alpha")} ${ws.resolve("outputs/beta")}")
        val catalog = scan(
            ws.toString(),
            ScanOptions(forceIgnoredPaths = state.filters.paths.toList(), forceIncludeFormats = listOf(".sqlite3")),
        )
        state.applyScan(catalog)
        assertEquals(
            listOf("outputs/alpha/alpha.py", "outputs/beta/beta.py", "outputs/beta/cache.sqlite3"),
            state.searchResults().map { it.relPath }.sorted(),
        )
        assertEquals(3, state.checked.size)
    }

    @Test
    fun includeLargeFilesChecksOversizedFilesAndUntickingUnchecksThem() {
        val root = Files.createTempDirectory("baic-large-")
        Files.writeString(root.resolve("small.py"), "print(1)\n")
        Files.writeString(root.resolve("big.py"), "x\n".repeat(3000))
        val state = HostState(maxFileLines = 3000)
        state.applyScan(scan(root.toString(), ScanOptions()))
        assertFalse("big.py" in state.checked)
        state.setLargeFileLimit(3000, forceBundle = true)
        assertTrue("big.py" in state.checked && "small.py" in state.checked)
        assertEquals(0, state.exportMaxFileLines())
        state.setLargeFileLimit(3000, forceBundle = false)
        assertFalse("big.py" in state.checked)
    }
}
