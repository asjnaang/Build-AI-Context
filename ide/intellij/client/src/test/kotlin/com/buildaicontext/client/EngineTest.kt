package com.buildaicontext.client

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test
import org.junit.jupiter.api.condition.DisabledOnOs
import org.junit.jupiter.api.condition.OS
import org.junit.jupiter.api.io.TempDir
import org.junit.jupiter.params.ParameterizedTest
import org.junit.jupiter.params.provider.ValueSource
import java.io.EOFException
import java.io.IOException
import java.nio.file.Files
import java.nio.file.Path
import java.security.MessageDigest
import java.util.concurrent.CopyOnWriteArrayList

@DisabledOnOs(OS.WINDOWS, disabledReason = "uses scripts as the engine")
class EngineTest {
    @TempDir lateinit var dir: Path

    private fun fake(mode: String) = Engine({ fakeEngine(dir, mode) }, "test 0", pingEveryMs = 50, pingTimeoutMs = 1000)

    @Test
    fun messagesKeepTheirTextAndBadOnesAreRefused() {
        val messages = listOf("""{"id":1,"text":"ünï\r\n\r\n"}""", "{}", "x".repeat(70_000))
        val input = messages.map { frame(it) }.reduce(ByteArray::plus).inputStream()
        assertEquals(messages, messages.map { readMessage(input) })
        assertNull(readMessage(input))
        assertThrows(IOException::class.java) { readMessage("Other: 1\r\n\r\n{}".byteInputStream()) }
        assertThrows(EOFException::class.java) { readMessage("Content-Length: 9\r\n\r\n{}".byteInputStream()) }
    }

    /** Starts the real engine through a script that writes down the process id, so a test can kill it. */
    private fun recorded(): Path {
        val script = dir.resolve("engine")
        Files.writeString(script, "#!/bin/sh\necho $$ >> '$dir/pids'\nexec '${engineProgram()}' \"$@\"\n")
        script.toFile().setExecutable(true)
        return script
    }

    private fun pids() = Files.readAllLines(dir.resolve("pids")).map { it.toLong() }

    private fun crash() = ProcessHandle.of(pids().last()).get().let {
        it.destroyForcibly()
        it.onExit().get()
    }

    @Test
    fun anEngineThatCrashesIsStartedAgainOnceAndGetsTheFiltersBack() {
        Engine(::recorded, "test 0").use { engine ->
            val session = WorkspaceSession(engine, smallPy)
            session.open(scanOptions())
            session.applyFilters(session.filters.copy(filename = "util"))
            crash()
            session.setSearch("src")
            assertEquals(listOf("src/util.py"), session.files(checkedOnly = true))
            assertEquals(2, pids().size)
            // A second crash before the next scan is reported; a new scan recovers.
            crash()
            assertThrows(RuntimeException::class.java) { session.setSearch("") }
            session.open(scanOptions())
            assertEquals(listOf("src/util.py"), session.files(checkedOnly = true))
        }
    }

    @Test
    fun aHungEngineIsStoppedWhileASlowOneIsLeftAlone() {
        fake("hung").use { engine ->
            val error = assertThrows(EngineStopped::class.java) { engine.request("work", mapOf("a" to 1), String::class.java) }
            assertEquals("The Build AI Context engine stopped (no answer).", error.message)
        }
        val stages = CopyOnWriteArrayList<String>()
        fake("slow").use { engine ->
            val options = RequestOptions(onProgress = stages::add)
            assertEquals("done", engine.request("work", mapOf("a" to 1), String::class.java, options))
        }
        assertEquals(listOf("half way"), stages)
    }

    @Test
    fun cancelingARequestTellsTheEngineWhichOne() {
        fake("quiet").use { engine ->
            val start = System.nanoTime()
            val options = RequestOptions(isCanceled = { System.nanoTime() - start > 300_000_000 })
            val error = assertThrows(EngineError::class.java) { engine.request("work", mapOf("a" to 1), String::class.java, options) }
            assertEquals(REQUEST_CANCELED, error.code)
        }
    }

    @Test
    fun anEngineThatSpeaksAnotherProtocolIsRefused() {
        fake("old").use { engine ->
            val error = assertThrows(EngineError::class.java) { engine.request("work", mapOf("a" to 1), String::class.java) }
            assertEquals("plugin and engine versions differ", error.message)
        }
    }

    @Test
    fun aProgramThatCannotStartIsNamed() {
        Engine({ dir.resolve("missing") }, "test 0").use { engine ->
            val error = assertThrows(EngineStopped::class.java) { engine.request("work", mapOf("a" to 1), String::class.java) }
            assertTrue(error.message!!.endsWith("security software may be blocking ${dir.resolve("missing")}"), error.message)
        }
    }

    @Test
    fun aClosedEngineEndsItsProgramAndTakesNoMoreWork() {
        val engine = Engine(::recorded, "test 0")
        WorkspaceSession(engine, smallPy).open(scanOptions())
        val program = ProcessHandle.of(pids().single()).get()
        engine.close()
        program.onExit().get()
        assertThrows(EngineStopped::class.java) { WorkspaceSession(engine, smallPy).open(scanOptions()) }
        assertEquals(1, pids().size)
    }

    @ParameterizedTest
    @ValueSource(strings = ["linux-x64", "windows-arm64"])
    fun thePackagedEngineIsCheckedAndCopiedPerVersion(key: String) {
        val name = if (key.startsWith("windows")) "baic.exe" else "baic"
        val sum = MessageDigest.getInstance("SHA-256").digest("engine 1".toByteArray()).joinToString("") { "%02x".format(it) }
        val bin = dir.resolve("bin").write("$key/$name" to "engine 1", "SHA256SUMS" to "$sum  $key/$name\n")
        val storage = dir.resolve("storage")
        val first = installEngine(bin, storage, "1.0.0", key)
        assertEquals("engine 1", Files.readString(first))
        assertEquals(!key.startsWith("windows"), Files.isExecutable(first))
        // A changed copy is replaced, and an update drops the old version's copy.
        Files.writeString(first, "changed")
        assertEquals("engine 1", Files.readString(installEngine(bin, storage, "1.0.0", key)))
        val second = installEngine(bin, storage, "2.0.0", key)
        assertTrue(Files.exists(second))
        assertFalse(Files.exists(first))
        Files.writeString(bin.resolve(key).resolve(name), "tampered")
        val damaged = assertThrows(IllegalStateException::class.java) { installEngine(bin, storage, "2.0.0", key) }
        assertEquals("The Build AI Context engine is damaged. Reinstall the plugin.", damaged.message)
        val unknown = assertThrows(IllegalStateException::class.java) { installEngine(bin, storage, "2.0.0", "plan9-x64") }
        assertEquals("Build AI Context does not support this platform yet (plan9-x64).", unknown.message)
    }

    @Test
    fun platformNamesMatchThePackagedFolders() {
        assertEquals("darwin-arm64", engineKey("Mac OS X", "aarch64"))
        assertEquals("darwin-x64", engineKey("Mac OS X", "x86_64"))
        assertEquals("linux-x64", engineKey("Linux", "amd64"))
        assertEquals("windows-x64", engineKey("Windows 11", "amd64"))
        assertEquals("windows-x86", engineKey("Windows 10", "x86"))
    }
}
