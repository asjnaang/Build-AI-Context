package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.io.TempDir
import java.nio.file.Path
import org.junit.jupiter.api.Test
import java.nio.file.Files

class GzipExportTest {
    @Test
    fun gzipExportWritesPromptAndRestoresBytes() {
        val dir = Files.createTempDirectory("baic-kt-gz-")
        Files.writeString(dir.resolve("hello.py"), "print(1)\n")
        val catalog = scan(dir.toString(), ScanOptions(includeSecretFiles = false))
        val selection = select(catalog, Filters())
        val out = Files.createTempDirectory("baic-kt-gz-out-")
        val restored = Files.createTempDirectory("baic-kt-gz-rest-")
        restored.toFile().deleteRecursively()
        val result = exportCatalog(
            catalog,
            selection,
            ExportOptions(
                outputDir = out.toString(),
                maxFileLines = 3000,
                redact = false,
                projectOverview = false,
                updateGitignore = false,
                transport = "tar-gz",
                task = "Explain the changed parser",
            ),
        )
        assertTrue(result.promptPath.endsWith("baic_prompt.md"))
        assertTrue(Files.readString(java.nio.file.Path.of(result.promptPath)).contains("tar+gzip+base64"))
        assertTrue(Files.readString(java.nio.file.Path.of(result.promptPath)).contains("Explain the changed parser"))
        val (dest, count) = restoreExport(java.nio.file.Path.of(result.outputDir), restored, true)
        assertEquals(1, count)
        assertEquals("print(1)\n", Files.readString(dest.resolve("hello.py")))
    }

    @Test
    fun restoresFilesWithAccentedAndOtherNonEnglishNames(@TempDir root: Path) = assertRestores(
        root,
        "docs/r\u00e9sum\u00e9.md",
        "\u65e5\u672c\u8a9e/\u30e1\u30e2.py",
        "emoji-\uD83D\uDE80.py",
        "\u00e9".repeat(60) + "/" + "\u00fc".repeat(60) + ".py",
        "plain.py",
    )

    @Test
    fun restoresFilesWithVeryLongPaths(@TempDir root: Path) = assertRestores(
        root,
        "a".repeat(120) + "/" + "b".repeat(120) + "/" + "c".repeat(120) + ".py",
        "plain.py",
    )

    private fun assertRestores(root: Path, vararg names: String) {
        val workspace = Files.createDirectory(root.resolve("workspace"))
        for (name in names) {
            val file = workspace.resolve(name)
            Files.createDirectories(file.parent)
            Files.writeString(file, "# $name\n")
        }
        val catalog = scan(workspace.toString())
        val out = root.resolve("export")
        exportCatalog(catalog, select(catalog, Filters()), ExportOptions(
            outputDir = out.toString(), transport = "tar-gz", updateGitignore = false,
        ))
        val (dest, count) = restoreExport(out, root.resolve("restored"), false)
        assertEquals(names.size, count)
        val unpacked = unpackWithTar(out, root)
        for (name in names) {
            assertEquals("# $name\n", Files.readString(dest.resolve(name)))
            assertEquals("# $name\n", Files.readString(unpacked.resolve(name)), "the system's tar reads $name")
        }
    }

    /** A second reader: our own restore could share a mistake with the code that writes the archive. */
    private fun unpackWithTar(export: Path, root: Path): Path {
        val target = Files.createDirectory(root.resolve("unpacked"))
        val payloads = Files.list(export).use { paths -> paths.filter { "_payload" in it.fileName.toString() }.toList() }
        assertTrue(payloads.isNotEmpty())
        for (payload in payloads) {
            val body = Files.readString(payload).trim().substringAfter("\n\n")
            val archive = Files.write(root.resolve("archive.tgz"), java.util.Base64.getMimeDecoder().decode(body))
            val tar = ProcessBuilder("tar", "-xzf", archive.toString(), "-C", target.toString()).redirectErrorStream(true)
            tar.environment()["LC_ALL"] = if ("Mac" in System.getProperty("os.name")) "en_US.UTF-8" else "C.UTF-8"
            val process = tar.start()
            val said = process.inputStream.bufferedReader().readText()
            assertEquals(0, process.waitFor(), said)
        }
        return target
    }

    @Test
    fun restoreRejectsChangedManifestHashAndPreservesDestination(@TempDir root: Path) {
        val workspace = Files.createDirectory(root.resolve("workspace"))
        Files.writeString(workspace.resolve("hello.py"), "print(1)\n")
        val catalog = scan(workspace.toString())
        val out = root.resolve("export")
        exportCatalog(catalog, select(catalog, Filters()), ExportOptions(
            outputDir = out.toString(), transport = "tar-gz", updateGitignore = false,
        ))
        val manifest = Files.list(out).use { paths ->
            paths.filter { it.fileName.toString().endsWith(".json") }.findFirst().orElseThrow()
        }
        val contents = Files.readString(manifest)
        val hash = Regex("""("payload_sha256"\s*:\s*")[0-9a-f]{64}""")
        val changed = hash.replace(contents) { it.groupValues[1] + "0".repeat(64) }
        assertTrue(contents != changed)
        Files.writeString(manifest, changed)
        val dest = Files.createDirectory(root.resolve("dest"))
        val marker = Files.writeString(dest.resolve("keep"), "keep")
        assertThrows(RestoreError::class.java) { restoreExport(out, dest, true) }
        assertEquals("keep", Files.readString(marker))
    }

    @Test
    fun restoresAllPayloadsAndRecordedMode(@TempDir root: Path) {
        val out = Files.createDirectory(root.resolve("export"))
        val files = listOf("first.sh", "second.sh").map { name ->
            val data = "#!/bin/sh\n# $name\n".toByteArray()
            GzipSource(name, "shell", data.size.toLong(), sha256OfBytes(data), data, 493, "text")
        }
        val parts = files.mapIndexed { index, file ->
            writeGzipExport(out, "workspace", "part${index + 1}", listOf(file))
        }
        val manifest = out.resolve("workspace_manifest_test.json")
        Files.writeString(manifest, Json.stringify(mapOf(
            "archive_entries" to parts.flatMap { it.archiveEntries },
            "transport" to mapOf(
                "format" to "tar+gzip+base64",
                "payloads" to parts.mapIndexed { index, part ->
                    part.payloadRecords.single() + mapOf("part" to index + 1, "part_count" to parts.size)
                },
            ),
        )))
        val (dest, count) = restoreExport(manifest, root.resolve("restored"))
        assertEquals(files.size, count)
        for (file in files) {
            val target = dest.resolve(file.relPath)
            assertTrue(Files.readAllBytes(target).contentEquals(file.data))
            if (Files.getFileStore(target).supportsFileAttributeView("posix")) {
                assertTrue(Files.isExecutable(target))
            }
        }
    }

    @Test
    fun splitExportReassemblesAnOversizedFile(@TempDir root: Path) {
        val data = kotlin.random.Random(17).nextBytes(7000)
        val source = GzipSource("fixture.bin", "config_docs", data.size.toLong(),
            sha256OfBytes(data), data, 420, "base64")
        val out = Files.createDirectory(root.resolve("export"))
        val result = writeGzipExport(out, "workspace", "test", listOf(source),
            payloadLimit = 4096)
        assertTrue(result.payloadPaths.size > 1)
        assertTrue(result.payloadPaths.all { Files.size(Path.of(it)) <= 4096 })

        val manifest = out.resolve("workspace_manifest_test.json")
        Files.writeString(manifest, Json.stringify(mapOf(
            "archive_entries" to result.archiveEntries,
            "transport" to mapOf(
                "format" to "tar+gzip+base64",
                "payloads" to result.payloadRecords,
                "reassembly" to result.reassembly,
            ),
        )))
        val (dest, count) = restoreExport(manifest, root.resolve("restored"))
        assertEquals(1, count)
        assertTrue(Files.readAllBytes(dest.resolve("fixture.bin")).contentEquals(data))
    }

    @Test
    fun forceIgnoredPathsIncludesGitignoredFile() {
        val dir = Files.createTempDirectory("baic-kt-force-")
        Files.writeString(dir.resolve("keep.py"), "print(0)\n")
        Files.writeString(dir.resolve("secret.py"), "print(1)\n")
        Files.writeString(dir.resolve(".gitignore"), "secret.py\n")
        val skipped = scan(dir.toString(), ScanOptions())
        assertTrue(skipped.files.none { it.relPath == "secret.py" })
        val forced = scan(dir.toString(), ScanOptions(forceIgnoredPaths = listOf("secret.py")))
        assertTrue(forced.files.any { it.relPath == "secret.py" })
    }

    @Test
    fun credentialFilesComeInWhenAskedFor(@TempDir root: Path) {
        val names = listOf(".env", ".env.local", "id_ed25519", "id_rsa", "server.key", "server.pem")
        for (name in names + "upper.PEM") Files.writeString(root.resolve(name), "A=1\n")
        Files.write(root.resolve("slides.key"), byteArrayOf(80, 75, 0, 0))
        fun found(secrets: Boolean) = scan(root.toString(), ScanOptions(includeSecretFiles = secrets)).files.map { it.relPath }
        assertEquals(emptyList<String>(), found(false))
        assertEquals(names, found(true))
    }

    @Test
    fun forcingANormalFolderBringsItsIgnoredFoldersIn(@TempDir root: Path) {
        for ((index, pattern) in listOf("app/runs/", "app/runs/*", "app/runs/**").withIndex()) {
            val dir = root.resolve("case$index")
            Files.createDirectories(dir.resolve("app/runs"))
            Files.writeString(dir.resolve(".gitignore"), "$pattern\n")
            Files.writeString(dir.resolve("app/main.py"), "a = 1\n")
            Files.writeString(dir.resolve("app/runs/run.json"), "{}\n")
            fun forced(vararg paths: String) =
                scan(dir.toString(), ScanOptions(forceIgnoredPaths = paths.toList())).files.map { it.relPath }.sorted()
            assertEquals(listOf("app/main.py"), forced(root.toString()))
            assertEquals(listOf("app/main.py", "app/runs/run.json"), forced("app"))
            assertEquals(forced("app"), forced("."))
            val all = scan(dir.toString()).files
            assertEquals(all, filterFilesByPaths(all, dir.toString(), listOf(dir.toString())).first)
        }
    }

    @Test
    fun paxHeaderNamesTheNextMember() {
        val long = "app/${"nested/".repeat(20)}Größe.kt"
        val body = " path=$long\n".toByteArray()
        val header = "${body.size + 3}".toByteArray() + body
        fun source(name: String, data: ByteArray) =
            GzipSource(name, "java_kotlin", data.size.toLong(), sha256OfBytes(data), data, 420, "text")
        val archive = packUstar(
            listOf(source("a", header), source("b", "long".toByteArray()), source("c.kt", "short".toByteArray())),
        )
        archive[156] = 'x'.code.toByte()
        assertEquals(
            listOf(long to "long", "c.kt" to "short"),
            unpackUstar(archive).map { (path, data) -> path to String(data) },
        )
    }
}
