package com.buildaicontext.client

import org.junit.jupiter.api.AfterEach
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.io.TempDir
import java.nio.file.Files
import java.nio.file.Path
import java.util.concurrent.CopyOnWriteArrayList

class WorkspaceSessionTest {
    @TempDir lateinit var dir: Path
    private val engine = Engine(::engineProgram, "test 0")

    @AfterEach
    fun close() = engine.close()

    private fun session(root: String = smallPy, transport: String = "tar-gz") =
        WorkspaceSession(engine, root).apply { open(scanOptions(transport = transport)) }

    @Test
    fun afterAScanFilesAreCheckedAndGroupedByFolder() {
        val session = session()
        assertTrue("main.py" in session.files(checkedOnly = true))
        assertTrue(session.rows.rows.any { it.folder && it.relPath == "src" && it.open })
        session.toggleFolder("src")
        assertFalse("src/util.py" in session.files())
        session.toggleFolder("src")
        assertTrue("src/util.py" in session.files())
    }

    @Test
    fun searchAndFormatComposeBeforeSelectAll() {
        val session = session()
        assertTrue(".py" in session.counts!!.formats)
        session.setVisibleChecked(false)
        session.setSearch("src")
        session.setFormat(".py")
        assertEquals(listOf("src/util.py"), session.files())
        session.setVisibleChecked(true)
        session.setSearch("python")
        assertEquals(listOf("main.py", "src/util.py"), session.files().sorted())
        assertEquals(listOf("src/util.py"), session.files(checkedOnly = true))
        assertEquals(1u, session.counts!!.checked)
    }

    @Test
    fun categoriesSwitchOffOneByOneDownToNoFiles() {
        val session = session()
        session.toggleCategory("python")
        assertFalse("main.py" in session.files())
        assertFalse(session.categoryChecked("python"))
        session.counts!!.categories.map { it.name }.filter { it != "python" }.forEach(session::toggleCategory)
        assertEquals(0u, session.counts!!.visible)
        session.toggleCategory("python")
        assertTrue("main.py" in session.files(checkedOnly = true))
    }

    @Test
    fun aLargeFileStartsUncheckedUntilTheLimitIsLifted() {
        val root = dir.write("small.py" to "print(1)\n", "big.py" to "x\n".repeat(3000))
        val session = session(root.toString(), "text")
        assertEquals(listOf("small.py"), session.files(checkedOnly = true))
        assertEquals(1u, session.counts!!.oversized)
        session.applyFilters(session.filters.copy(maxFileLines = 0u))
        assertEquals(listOf("big.py", "small.py"), session.files(checkedOnly = true).sorted())
        session.applyFilters(session.filters.copy(maxFileLines = 3000u))
        assertEquals(listOf("small.py"), session.files(checkedOnly = true))
    }

    @Test
    fun filtersTypedBeforeTheFirstScanAreSentWithIt() {
        val session = WorkspaceSession(engine, smallPy)
        session.applyFilters(session.filters.copy(filename = "util"))
        session.setSearch("src")
        session.open(scanOptions())
        assertEquals(listOf("src/util.py"), session.files())
    }

    @Test
    fun addingTheSamePathTwiceKeepsOneEntry() {
        val session = session()
        session.addPath("src/util.py")
        session.addPath("src/util.py")
        assertEquals("src/util.py", session.filters.paths)
        assertEquals(listOf("src/util.py"), session.files(checkedOnly = true))
    }

    @Test
    fun aGzipExportRestoresTheExportedFiles() {
        val root = dir.resolve("ws").write("ünïcode.py" to "a\n", "b/c.md" to "c\n", "skip.py" to "s\n")
        val session = session(root.toString())
        session.toggleFile("skip.py", false)
        val stages = CopyOnWriteArrayList<String>()
        val result = session.export(exportOptions(""), RequestOptions(onProgress = stages::add))
        assertEquals(2u, result.filesExported)
        assertTrue("Writing export" in stages, stages.toString())
        val dest = dir.resolve("dest")
        assertEquals(2u, restoreExport(engine, result.outputDir, dest.toString(), false).restoredCount)
        assertEquals(mapOf("b/c.md" to "c\n", "ünïcode.py" to "a\n"), dest.tree())
        val again = assertThrows(EngineError::class.java) { restoreExport(engine, result.outputDir, dest.toString(), false) }
        assertTrue(again.message!!.startsWith("Output is not empty"), again.message)
        restoreExport(engine, result.outputDir, dest.toString(), true)
    }

    @Test
    fun changingThePackageTypeKeepsTheTicksAndOtherScansStartOver() {
        val session = session()
        session.toggleFile("main.py", false)
        session.open(scanOptions(transport = "text"), keepChecks = true)
        assertFalse("main.py" in session.files(checkedOnly = true))
        session.open(scanOptions())
        assertTrue("main.py" in session.files(checkedOnly = true))
    }

    @Test
    fun aRefusedFilterAndACanceledScanLeaveTheLastSelection() {
        val session = session()
        val before = session.counts
        assertThrows(EngineError::class.java) {
            session.applyFilters(session.filters.copy(categories = listOf("cobol"), categoriesConstrained = true))
        }
        assertFalse(session.filters.categoriesConstrained)
        val canceled = assertThrows(EngineError::class.java) { session.open(scanOptions("src"), request = RequestOptions({ true })) }
        assertEquals(REQUEST_CANCELED, canceled.code)
        assertEquals(before, session.counts)
        session.setSearch("util")
        assertEquals(listOf("src/util.py"), session.files())
    }

    @Test
    fun onlyAWindowOfRowsIsLoadedAndScrollingMovesIt() {
        dir.write(*Array(500) { "f%03d.py".format(it) to "x\n" })
        val session = session(dir.toString())
        assertEquals(500u, session.rows.total)
        assertEquals(ROW_WINDOW, session.rows.rows.size)
        session.showRows(400)
        assertEquals("f400.py", session.files().first())
        // A search that leaves fewer rows goes back to the top.
        session.setSearch("f00")
        assertEquals(0u, session.rows.offset)
        assertEquals(10, session.rows.rows.size)
    }

    @Test
    fun theTreeAndTheGraphAreWrittenToTheWorkspace() {
        val session = session(dir.write("a.py" to "def f():\n    pass\n").toString())
        assertTrue("a.py" in Files.readString(Path.of(session.writeTree(noSplit = false, updateGitignore = false).paths.single())))
        assertTrue("f" in Files.readString(Path.of(session.writeGraph("json", noSplit = false, updateGitignore = false).paths.single())))
    }
}
