package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.DynamicTest
import org.junit.jupiter.api.Test
import java.nio.file.Path
import org.junit.jupiter.api.TestFactory
import java.nio.file.Files

class PathInputTest {
    private val spec = Json.parse(Files.readString(testdataRoot().resolve("path-input-cases.json"))) as Map<*, *>
    private val ws = testdataRoot().resolve(spec["workspace"] as String).toAbsolutePath().normalize().toString()
    private fun fill(text: String) = text.replace("{ws}", ws)

    @TestFactory
    fun splitPathInputMatchesSharedCases(): List<DynamicTest> = (spec["cases"] as List<*>).map { raw ->
        val case = raw as Map<*, *>
        DynamicTest.dynamicTest(case["name"] as String) {
            val expected = (case["expected"] as List<*>).map { fill(it as String) }
            assertEquals(expected, splitPathInput(fill(case["input"] as String), ws))
        }
    }

    @Test
    fun pastedPathsWithSavedIgnoredSettingSelectExactlyThePastedFolders() {
        val out = { name: String -> "$ws/outputs/$name" }
        val state = HostState()
        // The owner's paste: one path per line, indented, one folder name with a space, one typo.
        state.setPaths("${out("alpha")}\n  ${out("beta")}\n  ${out("run with space")}\n  ${out("nope")}", ws)
        val forced = forcedScanPaths(true, out("alpha"), state.filters.paths.toList(), ws)
        state.applyScan(scan(ws, ScanOptions(forceIgnoredPaths = forced)))
        assertEquals(
            listOf("outputs/alpha/alpha.py", "outputs/beta/beta.py", "outputs/run with space/notes.py"),
            state.checked.sorted(),
        )
        assertEquals(listOf(out("nope")), state.unmatchedPaths())
        assertTrue(unmatchedPathsNote(state.unmatchedPaths(), true).startsWith("1 path matched no files: "))
    }

    @Test
    fun forcedScanPathsIsEmptyWhenUnticked() {
        assertEquals(emptyList<String>(), forcedScanPaths(false, "outputs/alpha", listOf("outputs/beta"), ws))
        assertEquals("", unmatchedPathsNote(emptyList(), false))
    }

    @Test
    fun pathInsideRefusesPathsOutsideTheFolder() {
        val root = Path.of("work", "app").toAbsolutePath().toString()
        assertEquals("src/a.py", pathInside(root, Path.of(root, "src", "a.py").toString()))
        assertEquals("..b/a.py", pathInside(root, Path.of(root, "..b", "a.py").toString()))
        assertEquals(".", pathInside(root, root))
        assertEquals(null, pathInside(root, Path.of("work", "app2", "a.py").toAbsolutePath().toString()))
        assertEquals(null, pathInside(root, Path.of(root, "..", "x.py").toString()))
    }

    @Test
    fun changingTheFolderKeepsOnlyExclusions() {
        val state = HostState()
        state.catalog = Catalog("/a", emptyList(), emptyMap())
        state.checked.add("a.py")
        state.searchQuery = "x"
        state.formatFilter = ".py"
        state.filters.paths.add("src")
        state.filters.excludePaths.add("docs")
        state.changeFolder()
        assertEquals(null, state.catalog)
        assertEquals(emptySet<String>(), state.checked)
        assertEquals("", state.searchQuery + state.formatFilter)
        assertEquals(emptyList<String>(), state.filters.paths)
        assertEquals(listOf("docs"), state.filters.excludePaths)
    }
}
