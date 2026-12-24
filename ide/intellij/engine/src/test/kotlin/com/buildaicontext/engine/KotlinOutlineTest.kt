package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Test
import java.nio.file.Files

/** Cases are shared with the CLI and the Rust core. */
class KotlinOutlineTest {
    @Test
    fun sharedCases() {
        val spec = Json.parse(Files.readString(testdataRoot().resolve("kotlin-outline-cases.json"))) as Map<*, *>
        for (case in (spec["cases"] as List<*>).map { it as List<*> }) {
            val wanted = if (case[1] == null) emptyList() else listOf(case[1] to case[2])
            assertEquals(wanted, kotlinOutline(case[0] as String), case[0] as String)
        }
        for (file in (spec["files"] as List<*>).map { it as Map<*, *> }) {
            val found = kotlinOutline(file["text"] as String).map { "${it.first} ${it.second}" }
            assertEquals(file["symbols"], found, file["name"] as String)
        }
    }
}
