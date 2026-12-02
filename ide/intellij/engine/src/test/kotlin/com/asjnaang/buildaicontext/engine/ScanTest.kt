package com.asjnaang.buildaicontext.engine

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
    fun scanPreservesExecutablePermission(@TempDir workspace: Path) {
        assumeTrue(Files.getFileStore(workspace).supportsFileAttributeView("posix"))
        val script = Files.writeString(workspace.resolve("run.sh"), "#!/bin/sh\n")
        Files.setPosixFilePermissions(script, PosixFilePermissions.fromString("rwxr-x---"))
        assertEquals(488, scan(workspace.toString()).files.single().mode)
    }
}
