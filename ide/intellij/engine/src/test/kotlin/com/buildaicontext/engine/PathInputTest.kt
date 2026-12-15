package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.DynamicTest
import org.junit.jupiter.api.Test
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
}
