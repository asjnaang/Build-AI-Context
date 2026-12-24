package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.nio.file.Files
import java.nio.file.Path

/** Text bundles, filetrees and graphs stay within the size limit. Bundle cases are shared with the CLI. */
class SizeLimitTest {
    private fun source(path: String, lines: List<String>) =
        SourceFile(path, "", "config_docs", lines.size, 0, "", lines)

    @Test
    fun textBundlesMatchTheSharedCases() {
        val spec = Json.parse(Files.readString(testdataRoot().resolve("size-limit-cases.json"))) as Map<*, *>
        for (raw in spec["bundles"] as List<*>) {
            val case = raw as Map<*, *>
            val name = case["name"] as String
            fun int(key: String) = (case[key] as Number?)?.toInt()
            val files = (case["files"] as Map<*, *>).map { (path, value) ->
                val (count, width, char) = value as List<*>
                source(path as String, List((count as Number).toInt()) { (char as String).repeat((width as Number).toInt()) })
            }
            val lines = int("max_lines")!!
            val (chunks, skipped) = splitIntoChunks(files, lines, false, 0, int("max_bytes"))
            val (bundles, _) = packChunks(chunks, lines, false, int("max_bytes"), int("first_bundle_bytes") ?: 0)
            val found = bundles.map { b -> b.map { "${it.relPath}:${it.startLine}-${it.endLine} ${it.chunkIndex}/${it.chunkCount}" } }
            assertEquals(case["expected"], found, name)
            assertEquals(case["skipped"] ?: emptyList<String>(), skipped.filter { it["reason"] == "line_exceeds_max_bytes" }.map { it["path"] }, name)
        }
    }

    @Test
    fun splitGraphAndTreeGetAPromptThatListsTheParts(@TempDir root: Path) {
        val ws = Files.createDirectories(root.resolve("ws"))
        for (i in 0 until 200) Files.writeString(ws.resolve("mod_$i.py"), "import os\n\ndef fn_$i():\n    pass\n")
        val catalog = scan(ws.toString(), ScanOptions())
        val writers = listOf(
            { writeStandaloneFiletree(catalog, false, 1_000) },
            { writeStandaloneGraph(catalog, "txt", false, 1_000) },
            { writeStandaloneGraph(catalog, "json", false, 1_000) },
        )
        val results = writers.map { write ->
            val result = write()
            assertTrue(result.paths.size > 1)
            assertTrue(result.paths.all { Files.size(Path.of(it)) <= 1_000 })
            val prompt = Files.readString(Path.of(result.promptPath!!))
            val places = result.paths.map { prompt.indexOf("`${Path.of(it).fileName}`") }
            assertTrue(places.first() > 0 && places == places.sorted())
            result
        }
        val names = results[0].paths.flatMap { Files.readAllLines(Path.of(it)) }.filter { it.endsWith(".py,") }
        assertEquals(200, names.size)
        val entries = results[2].paths.sumOf { ((Json.parse(Files.readString(Path.of(it))) as Map<*, *>)["catalog"] as List<*>).size }
        assertEquals(200, entries)
        val whole = writeStandaloneGraph(catalog, "json", false, null)
        assertEquals(generateGraph(catalog.files, ws.toString(), "json"), Files.readString(Path.of(whole.paths.single())))
        assertNull(whole.promptPath)
    }

    @Test
    fun splitPartsMatchTheCliPartForPart() {
        val spec = Json.parse(Files.readString(testdataRoot().resolve("size-limit-cases.json"))) as Map<*, *>
        for (raw in spec["maps"] as List<*>) {
            val case = raw as Map<*, *>
            fun int(key: String) = (case[key] as Number).toInt()
            val files = (0 until int("files")).map { source("${case["prefix"]}_$it.py", listOf("def fn_$it(): pass")) }
            val parts = when (case["kind"]) {
                "tree" -> filetreeForText(files, "/ws", int("max_bytes")).second
                else -> generateGraphParts(files, "/ws", case["kind"] as String, int("max_bytes"))
            }
            assertEquals(case["part_bytes"], parts.map { utf8Size(it) }, case["kind"] as String)
        }
    }
}
