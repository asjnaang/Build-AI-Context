package com.buildaicontext.client

import com.buildaicontext.protocol.InitializeParams
import com.buildaicontext.protocol.InitializeResult
import com.buildaicontext.protocol.PROTOCOL_VERSION
import com.google.gson.Gson
import com.google.gson.JsonElement
import com.google.gson.JsonObject
import com.google.gson.JsonParser
import java.io.EOFException
import java.io.IOException
import java.io.InputStream
import java.nio.file.Path
import java.util.concurrent.CompletableFuture
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import java.util.concurrent.atomic.AtomicInteger
import kotlin.concurrent.thread

const val REQUEST_CANCELED = -32800

/** The engine has no session for the folder: it was started again, or it dropped the session after a fault. */
const val NO_SESSION = -32003

/** The engine refused or could not finish a request; the message is meant for the user. */
class EngineError(message: String, val code: Int) : RuntimeException(message)

/** The engine stopped, or stopped answering, before it replied. */
class EngineStopped(message: String) : RuntimeException(message)

/** What a request reports while it runs, and how it is told to end early. Both are called on other threads. */
class RequestOptions(
    val isCanceled: () -> Boolean = { false },
    val onProgress: (String) -> Unit = {},
)

/** The next message framed with a Content-Length header, or null when the stream ended between messages. */
internal fun readMessage(input: InputStream): String? {
    var length = -1
    val line = StringBuilder()
    while (true) {
        when (val byte = input.read()) {
            -1 -> if (line.isEmpty() && length < 0) return null else throw EOFException("the engine's output was cut off")
            '\n'.code -> {
                val header = line.trim().toString()
                line.clear()
                if (header.isEmpty()) {
                    if (length < 0) throw IOException("the engine sent a message without a length")
                    val body = input.readNBytes(length)
                    if (body.size < length) throw EOFException("the engine's output was cut off")
                    return body.toString(Charsets.UTF_8)
                }
                if (header.startsWith("content-length:", ignoreCase = true)) {
                    length = header.substringAfter(':').trim().toIntOrNull() ?: -1
                }
            }
            else -> line.append(byte.toChar())
        }
    }
}

internal fun frame(body: String): ByteArray {
    val bytes = body.toByteArray()
    return "Content-Length: ${bytes.size}\r\n\r\n".toByteArray() + bytes
}

/**
 * One `baic serve` process. It starts on the first request, and again on the next one after it stopped.
 * Requests block, so never make one on the IDE's event thread.
 *
 * @param binary returns the program to start; called for every start
 * @param client client name and version, for the engine's logs
 * @param pingEveryMs how often a busy engine is pinged
 * @param pingTimeoutMs how long it may take to answer before it counts as hung
 */
class Engine(
    private val binary: () -> Path,
    private val client: String,
    private val log: (String) -> Unit = {},
    private val pingEveryMs: Long = 5_000,
    private val pingTimeoutMs: Long = 15_000,
) : AutoCloseable {
    private val gson = Gson()
    private val ids = AtomicInteger()
    @Volatile private var running: Running? = null
    @Volatile private var closed = false

    private class Pending(val onProgress: (String) -> Unit) {
        val answer = CompletableFuture<JsonElement?>()
    }

    private class Running(val process: Process) {
        val pending = ConcurrentHashMap<Int, Pending>()
        @Volatile var stopReason: String? = null
    }

    fun <T> request(method: String, params: Any, type: Class<T>, options: RequestOptions = RequestOptions()): T {
        if (options.isCanceled()) throw EngineError("Canceled.", REQUEST_CANCELED)
        return gson.fromJson(send(started(), method, params, options), type)
    }

    /** Ask the engine to leave; it is killed when it does not within two seconds. */
    override fun close() {
        closed = true
        val run = running ?: return
        write(run, message("exit"))
        runCatching { run.process.outputStream.close() }
        CompletableFuture.delayedExecutor(2, TimeUnit.SECONDS).execute { run.process.destroyForcibly() }
    }

    @Synchronized
    private fun started(): Running {
        if (closed) throw EngineStopped("The engine was shut down.")
        running?.takeIf { it.stopReason == null }?.let { return it }
        val program = binary()
        val process = try {
            ProcessBuilder(program.toString(), "serve").start()
        } catch (error: IOException) {
            throw EngineStopped("${error.message}. It could not start; security software may be blocking $program")
        }
        val run = Running(process)
        running = run
        if (closed) stop(run, "shut down")
        thread(isDaemon = true, name = "baic engine output") { readAnswers(run) }
        thread(isDaemon = true, name = "baic engine log") { process.errorReader().forEachLine(log) }
        try {
            val answer = send(run, "initialize", InitializeParams(PROTOCOL_VERSION.toUInt(), client), RequestOptions())
            log("engine ${gson.fromJson(answer, InitializeResult::class.java).engine} started")
        } catch (error: Exception) {
            stop(run, "initialize failed")
            throw error
        }
        return run
    }

    private fun readAnswers(run: Running) {
        val reason = try {
            run.process.inputStream.buffered().use { input ->
                while (true) receive(run, JsonParser.parseString(readMessage(input) ?: break).asJsonObject)
            }
            if (run.process.waitFor(2, TimeUnit.SECONDS)) "exit ${run.process.exitValue()}" else "its output ended"
        } catch (error: Exception) {
            error.message ?: error.toString()
        }
        stop(run, reason)
    }

    private fun receive(run: Running, message: JsonObject) {
        if (message["method"]?.asString == "$/progress") {
            val progress = message.getAsJsonObject("params")
            run.pending[progress["id"].asInt]?.onProgress?.invoke(progress["message"].asString)
            return
        }
        val answer = message["id"]?.takeIf { it.isJsonPrimitive }?.let { run.pending[it.asInt] }?.answer ?: return
        val error = message["error"]?.takeIf { it.isJsonObject }?.asJsonObject
        if (error == null) answer.complete(message["result"])
        else answer.completeExceptionally(EngineError(error["message"].asString, error["code"].asInt))
    }

    private fun send(run: Running, method: String, params: Any, options: RequestOptions): JsonElement? {
        val (id, call) = post(run, method, params, options.onProgress)
        var cancelSent = false
        var pingAt = System.nanoTime()
        var ping: Pair<Int, Pending>? = null
        try {
            while (true) {
                try {
                    return call.answer.get(POLL_MS, TimeUnit.MILLISECONDS)
                } catch (error: ExecutionException) {
                    throw error.cause ?: error
                } catch (_: TimeoutException) {
                    // Still working.
                }
                if (!cancelSent && options.isCanceled()) {
                    cancelSent = true
                    write(run, message("$/cancelRequest", mapOf("id" to id)))
                }
                // The engine answers pings even while it works, so silence means it hangs.
                val waited = TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - pingAt)
                val asked = ping
                if (asked != null && asked.second.answer.isDone) {
                    run.pending.remove(asked.first)
                    ping = null
                    pingAt = System.nanoTime()
                } else if (asked != null && waited >= pingTimeoutMs) {
                    stop(run, "no answer")
                } else if (asked == null && waited >= pingEveryMs) {
                    ping = post(run, "ping", emptyMap<String, Any>()) {}
                    pingAt = System.nanoTime()
                }
            }
        } finally {
            run.pending.remove(id)
            ping?.let { run.pending.remove(it.first) }
        }
    }

    private fun post(run: Running, method: String, params: Any, onProgress: (String) -> Unit): Pair<Int, Pending> {
        val id = ids.incrementAndGet()
        val call = Pending(onProgress)
        run.pending[id] = call
        write(run, message(method, params, id))
        run.stopReason?.let { call.answer.completeExceptionally(stopped(it)) }
        return id to call
    }

    private fun message(method: String, params: Any? = null, id: Int? = null): String =
        gson.toJson(listOfNotNull(
            "jsonrpc" to "2.0",
            id?.let { "id" to it },
            "method" to method,
            params?.let { "params" to it },
        ).toMap())

    private fun write(run: Running, body: String) {
        val output = run.process.outputStream
        try {
            synchronized(output) {
                output.write(frame(body))
                output.flush()
            }
        } catch (_: IOException) {
            // The engine has gone; the thread that reads its answers reports it.
        }
    }

    private fun stopped(reason: String) = EngineStopped("The Build AI Context engine stopped ($reason).")

    private fun stop(run: Running, reason: String) {
        synchronized(run) {
            if (run.stopReason != null) return
            run.stopReason = reason
        }
        if (!closed) log("engine stopped: $reason")
        run.process.destroyForcibly()
        run.pending.values.forEach { it.answer.completeExceptionally(stopped(reason)) }
    }

    private companion object {
        /** How soon a cancel reaches the engine; an answer never waits for it. */
        const val POLL_MS = 50L
    }
}
