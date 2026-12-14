package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.io.TempDir
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.attribute.PosixFilePermissions

class ScanTest {
    @Test
    fun scanFindsSupportedFilesAndSkipsSecretsAndExcludedDirs() {
        val catalog = scan(smallPyWorkspace().toString(), ScanOptions(includeSecretFiles = false))
        val rels = catalog.files.map { it.relPath }
        assertTrue(rels.contains("main.py"))
        assertTrue(rels.contains("src/util.py"))
        assertTrue(rels.contains("README.md"))
        assertFalse(rels.any { it.contains("node_modules") })
        assertFalse(rels.contains(".env"))
        assertEquals("python", catalog.files.find { it.relPath == "main.py" }?.category)
        assertEquals(listOf("README.md", "main.py", "src/util.py"), rels)
    }

    @Test
    fun absoluteForcedPathsIncludeSeveralIgnoredDirectoriesUnderTheWorkspace() {
        val workspace = testdataRoot().resolve("workspaces/forced-paths")
        val alpha = workspace.resolve("outputs/alpha").toAbsolutePath().normalize().toString()
        val beta = workspace.resolve("outputs/beta").toAbsolutePath().normalize().toString()
        val catalog = scan(
            workspace.toString(),
            ScanOptions(
                forceIgnoredPaths = listOf(alpha, beta),
                forceIncludeFormats = listOf(".sqlite3"),
            ),
        )
        val ignored = catalog.files.map { it.relPath }.filter { it.startsWith("outputs/") }
        assertEquals(
            listOf("outputs/alpha/alpha.py", "outputs/beta/beta.py", "outputs/beta/cache.sqlite3"),
            ignored,
        )
    }

    @Test
    fun scanPreservesExecutablePermission(@TempDir workspace: Path) {
        assumeTrue(Files.getFileStore(workspace).supportsFileAttributeView("posix"))
        val script = Files.writeString(workspace.resolve("run.sh"), "#!/bin/sh\n")
        Files.setPosixFilePermissions(script, PosixFilePermissions.fromString("rwxr-x---"))
        assertEquals(488, scan(workspace.toString()).files.single().mode)
    }
}
