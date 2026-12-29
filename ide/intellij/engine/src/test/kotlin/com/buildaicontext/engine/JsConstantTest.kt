package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import java.nio.file.Files

/** Cases are shared with the CLI and the Rust core. */
class JsConstantTest {
    @Test
    fun sharedCases() {
        val spec = Json.parse(Files.readString(testdataRoot().resolve("js-constant-cases.json"))) as Map<*, *>
        for (case in (spec["cases"] as List<*>).map { it as Map<*, *> }) {
            val found = outlineLines(".ts", case["text"] as String).filter { it.startsWith("const ") || it.startsWith("fn ") }
            assertEquals(case["symbols"], found.sorted(), case["name"] as String)
        }
    }
}
