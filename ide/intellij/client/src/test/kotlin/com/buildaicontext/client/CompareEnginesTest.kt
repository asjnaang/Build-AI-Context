package com.buildaicontext.client

import com.buildaicontext.engine.Catalog
import com.buildaicontext.engine.ExportOptions
import com.buildaicontext.engine.HostState
import com.buildaicontext.engine.ScanOptions
import com.buildaicontext.engine.exportCatalog
import com.buildaicontext.engine.scan
import com.buildaicontext.protocol.OpenParams
import com.buildaicontext.protocol.Page
import com.buildaicontext.protocol.PageParams
import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.CsvSource
import org.junit.jupiter.params.provider.ValueSource
import java.nio.file.Files
import java.nio.file.Path

/**
 * The Kotlin engine the plugin ships today against the program it moves to, through the same calls the panel makes.
 * The tests named `known...` hold the differences a user will notice; a new difference fails one of the others.
 */
class CompareEnginesTest {
    @TempDir lateinit var dir: Path
    private val engine = Engine(::engineProgram, "test 0")

    @AfterEach
    fun close() = engine.close()

    private data class Shown(val path: String, val category: String, val lines: Int, val checked: Boolean, val large: Boolean)

    private fun shown(state: HostState): List<Shown> {
        val (included, large) = state.visibleFiles()
        return (included.map { it to false } + large.map { it to true })
            .map { (file, big) -> Shown(file.relPath, file.category, file.lineCount, file.relPath in state.checked, big) }
            .sortedBy { it.path }
    }

    private fun shown(session: WorkspaceSession): List<Shown> {
        val files = mutableListOf<Shown>()
        do {
            val page = engine.request("session/page", PageParams(session.root, files.size.toUInt(), 100u), Page::class.java)
            page.rows.mapTo(files) { Shown(it.relPath, it.category, it.lineCount.toInt(), it.checked, it.oversized) }
        } while (page.rows.isNotEmpty() && files.size < page.visible.toInt())
        return files.sortedBy { it.path }
    }

    private fun both(root: Path, kotlin: ScanOptions = ScanOptions(), rust: OpenParams = scanOptions()) =
        HostState().apply { applyScan(scan(root.toString(), kotlin)) } to
            WorkspaceSession(engine, root.toString()).apply { open(rust) }

    @ParameterizedTest
    @ValueSource(strings = ["binary-formats", "edge", "forced-paths", "path-input", "small-py"])
    fun bothShowAndTickTheSameFiles(name: String) {
        val root = workspaces.resolve(name)
        val (state, session) = both(root, rust = scanOptions(transport = "text"))
        fun same(step: String) {
            assertEquals(shown(state), shown(session), step)
            assertEquals(state.unmatchedPaths(), session.counts!!.missingPaths, step)
        }
        same("after the scan")
        assertEquals(state.availableFormats(), session.counts!!.formats.sorted())
        for (text in listOf("main util", "src")) {
            state.setKeywords(text)
            session.applyFilters(session.filters.copy(keywords = text))
            same("keywords $text")
        }
        state.setKeywords("")
        state.setNameFilters("a")
        session.applyFilters(session.filters.copy(keywords = "", filename = "a"))
        same("filename")
        state.setNameFilters("")
        for (paths in listOf("src, no/such/file.py", "$root/src $root/notes")) {
            state.setPaths(paths, root.toString())
            session.applyFilters(session.filters.copy(filename = "", paths = paths))
            same("paths $paths")
        }
        state.setPaths("")
        session.applyFilters(session.filters.copy(paths = ""))
        state.setResultsChecked(false)
        session.setVisibleChecked(false)
        state.searchQuery = "s"
        session.setSearch("s")
        state.setResultsChecked(true)
        session.setVisibleChecked(true)
        same("ticks follow the search")
        state.searchQuery = ""
        session.setSearch("")
        same("search cleared")
    }

    @Test
    fun forcedFoldersAndExcludedFormatsBringTheSameFiles() {
        val forced = workspaces.resolve("forced-paths")
        val (state, session) = both(
            forced,
            ScanOptions(forceIgnoredPaths = listOf("outputs/alpha", "outputs/beta"), forceIncludeFormats = listOf(".sqlite3")),
            scanOptions().copy(forcedPaths = "outputs/alpha, outputs/beta", forceIncludeFormats = listOf(".sqlite3")),
        )
        assertTrue(shown(state).any { it.path == "outputs/beta/cache.sqlite3" })
        assertEquals(shown(state), shown(session))
        val (fewer, fewerSession) = both(
            Path.of(smallPy), ScanOptions(excludeFormats = listOf("md")), scanOptions().copy(excludeFormats = "md"),
        )
        assertEquals(shown(fewer), shown(fewerSession))
    }

    private fun sample() = dir.resolve("ws").write(
        "src/main.py" to "def main():\n    return 1\n",
        "src/ünïcode.md" to "# Ünï\n",
        "web/app.ts" to "export const url = 'https://example.com';\n",
        "config.yaml" to "password: hunter2hunter2\n",
        "data/long.txt" to "line\n".repeat(3200),
    )

    private fun kotlinExport(catalog: Catalog, state: HostState, transport: String, redact: Boolean) = exportCatalog(
        catalog, state.exportSelection(),
        ExportOptions(dir.resolve("kotlin").toString(), redact = redact, updateGitignore = false, transport = transport),
    )

    @Test
    fun aGzipExportOfEitherHoldsTheSameFiles() {
        val (state, session) = both(sample())
        val kotlin = kotlinExport(state.catalog!!, state, "tar-gz", false)
        val rust = session.export(exportOptions(dir.resolve("rust").toString()))
        assertEquals(kotlin.filesExported, rust.filesExported.toInt())
        val (fromKotlin, fromRust) = listOf(kotlin.outputDir, rust.outputDir).mapIndexed { index, export ->
            val dest = dir.resolve("restored-$index")
            restoreExport(engine, export, dest.toString(), false)
            dest.tree()
        }
        assertEquals(setOf("config.yaml", "src/main.py", "src/ünïcode.md", "web/app.ts"), fromKotlin.keys)
        assertEquals(fromKotlin, fromRust)
    }

    @ParameterizedTest
    @ValueSource(booleans = [false, true])
    fun aTextExportOfEitherHoldsTheSameBundle(redact: Boolean) {
        val (state, session) = both(sample(), rust = scanOptions(transport = "text"))
        val kotlin = kotlinExport(state.catalog!!, state, "text", redact)
        val rust = session.export(exportOptions(dir.resolve("rust").toString(), "text", redact))
        fun bundle(folder: String) = Files.list(Path.of(folder)).use { names ->
            names.filter { "_bundle_001" in it.fileName.toString() }.toList().single()
        }.let { Files.readString(it) }.replace(Regex("""\d{8}T\d{6}Z?|\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d[^\s"]*"""), "TIME")
        val expected = bundle(kotlin.outputDir)
        assertEquals(!redact, "hunter2hunter2" in expected)
        assertEquals(expected, bundle(rust.outputDir))
    }

    /** Exclude paths takes out only the folder that was named; the Kotlin engine took out every folder of that name. */
    @ParameterizedTest
    @CsvSource("docs, 'web/docs/b.md'", "web/docs, ''")
    fun knownExcludePathsKeepsNestedFoldersOfTheSameName(excluded: String, broughtBack: String) {
        val root = dir.write("docs/a.md" to "a\n", "web/docs/b.md" to "b\n", "web/c.ts" to "c\n")
        val (state, session) = both(root, rust = scanOptions(excludePaths = excluded))
        state.filters.excludePaths.add(excluded)
        state.applyScan(state.catalog!!)
        val before = shown(state).map { it.path }
        assertEquals((before + listOf(broughtBack).filter { it.isNotEmpty() }).sorted(), shown(session).map { it.path })
    }

    /** In gzip, lines are counted by line ends only, as the CLI does; the Kotlin engine counts every kind of break. */
    @Test
    fun knownGzipCountsLinesByLineEndsOnly() {
        val (state, session) = both(workspaces.resolve("edge"))
        val before = shown(state).associate { it.path to it.lines }
        assertEquals(mapOf("separators.py" to 4), shown(session).filter { it.lines != before[it.path] }.associate { it.path to it.lines })
        assertEquals(8, before["separators.py"])
    }

    /** The code graph lists a method once under its class, and no longer calls a nested function a method. */
    @Test
    fun knownGraphDiffersForNestedPythonFunctions() {
        val root = dir.write("a.py" to "class A:\n    def outer(self):\n        def inner():\n            pass\n        return inner\n")
        val (state, session) = both(root)
        val kotlin = com.buildaicontext.engine.writeStandaloneGraph(state.catalog!!, "txt", false)
        val before = Files.readString(Path.of(kotlin.paths.single()))
        val after = Files.readString(Path.of(session.writeGraph("txt", noSplit = false, updateGitignore = false).paths.single()))
        assertTrue("inner" in before, before)
        assertTrue("outer" in after && "inner" !in after, after)
    }
}
