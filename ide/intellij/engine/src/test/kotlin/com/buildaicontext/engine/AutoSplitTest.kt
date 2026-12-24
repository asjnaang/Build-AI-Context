package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertArrayEquals
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.io.ByteArrayOutputStream
import java.nio.file.Files
import java.nio.file.Path
import java.security.MessageDigest
import java.util.Base64

/** A single payload over the cap is written as split parts. Cases are shared with the CLI. */
class AutoSplitTest {
    private val spec = Json.parse(Files.readString(testdataRoot().resolve("auto-split-cases.json"))) as Map<*, *>

    private fun digest(data: ByteArray) = MessageDigest.getInstance("SHA-256").digest(data)

    private fun content(index: Int, size: Int): ByteArray {
        val out = ByteArrayOutputStream()
        var block = 0
        while (out.size() < size) out.write(digest("$index:${block++}".toByteArray()))
        return out.toByteArray().copyOf(size)
    }

    private fun source(index: Int, size: Int): GzipSource {
        val data = content(index, size)
        val hash = digest(data).joinToString("") { "%02x".format(it) }
        return GzipSource("f${index.toString().padStart(4, '0')}.bin", "config_docs", size.toLong(), hash, data, 420, "base64")
    }

    @Test
    fun sharedCases(@TempDir root: Path) {
        val limit = (spec["split_payload_max_bytes"] as Number).toInt()
        for ((number, raw) in (spec["cases"] as List<*>).withIndex()) {
            val case = raw as Map<*, *>
            val name = case["name"] as String
            val sources = (case["files"] as List<*>).mapIndexed { index, size -> source(index, (size as Number).toInt()) }
            val out = Files.createDirectories(root.resolve("case$number"))
            val cap = (case["max_output_bytes"] as Number?)?.toInt() ?: run {
                val probe = writeGzipExport(Files.createDirectories(root.resolve("probe$number")), "ws", "20260101T000000", sources)
                Files.size(Path.of(probe.payloadPaths.single())).toInt() + (case["at_payload_size"] as Number).toInt()
            }
            val result = writeGzipExport(out, "ws", "20260101T000000", sources, payloadLimit = limit, maxOutputBytes = cap)
            assertEquals(case["split"], result.autoSplit, name)
            assertEquals(case["split"], "payload_part" in result.archiveEntries.first(), name)
            if (case["split"] == false) assertEquals(1, result.payloadPaths.size, name)
            assertTrue(result.payloadPaths.all { Regex("_part_\\d{3}_of_\\d{3}_").containsMatchIn(it) == case["split"] }, name)
            assertTrue(result.payloadPaths.all { Files.size(Path.of(it)) <= limit }, name)
            Files.writeString(out.resolve("ws_manifest_1.json"), Json.stringify(mapOf(
                "archive_entries" to result.archiveEntries,
                "transport" to mapOf(
                    "format" to "tar+gzip+base64", "payloads" to result.payloadRecords, "reassembly" to result.reassembly,
                ),
            )))
            val (dest, count) = restoreExport(out, root.resolve("restored$number"))
            assertEquals(sources.size, count, name)
            for (s in sources) assertArrayEquals(s.data, Files.readAllBytes(dest.resolve(s.relPath)), name)
        }
    }

    @Test
    fun writesAsFewPartsAsFit(@TempDir root: Path) {
        // Random data does not compress, so a 20,000-byte payload holds about 14 kB of files.
        val shapes = mapOf(
            "three pairs that fill three parts" to (listOf(9000, 9000, 9000, 4500, 4500, 4500) to 3),
            "halving the list would leave gaps" to (listOf(4000, 4000, 4000, 4000, 4000, 4000, 4000) to 3),
            "the small files fit beside the large" to (listOf(12500, 500, 500, 12500, 12500) to 3),
        )
        for ((number, shape) in shapes.entries.withIndex()) {
            val (sizes, parts) = shape.value
            val out = Files.createDirectories(root.resolve("few$number"))
            val sources = sizes.mapIndexed { index, size -> source(index, size) }
            val result = writeGzipExport(out, "ws", "20260101T000000", sources, payloadLimit = 20000)
            assertEquals(parts, result.payloadPaths.size, shape.key)
            assertTrue(result.payloadPaths.all { Files.size(Path.of(it)) <= 20000 }, shape.key)
        }
    }

    @Test
    fun exportOverTheCapSaysSoInTheManifest(@TempDir root: Path) {
        val ws = Files.createDirectories(root.resolve("ws"))
        for (index in 0 until 6) {
            Files.write(ws.resolve("blob_$index.txt"), Base64.getMimeEncoder(76, "\n".toByteArray()).encode(content(index, 2_500_000)))
        }
        val catalog = scan(ws.toString(), ScanOptions())
        val out = root.resolve("out")
        val result = exportCatalog(catalog, select(catalog, Filters()), ExportOptions(outputDir = out.toString(), transport = "tar-gz", maxFileLines = 0))
        val transport = (Json.parse(Files.readString(Path.of(result.manifestPath))) as Map<*, *>)["transport"] as Map<*, *>
        assertEquals(true, transport["split"])
        assertEquals(MAX_OUTPUT_BYTES, ((transport["auto_split"] as Map<*, *>)["max_output_bytes"] as Number).toInt())
        assertTrue(result.bundlePaths.size >= 2)
        assertEquals(6, restoreExport(out, root.resolve("restored")).second)
    }
}
