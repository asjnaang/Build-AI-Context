package com.buildaicontext.client

import com.buildaicontext.protocol.PROTOCOL_VERSION
import com.google.gson.JsonParser
import java.nio.file.Files
import java.nio.file.Path
import kotlin.concurrent.thread

/** A program that speaks the protocol and misbehaves as its first argument says. */
fun main(args: Array<String>) {
    fun send(rest: String) = synchronized(System.out) {
        System.out.write(frame("""{"jsonrpc":"2.0",$rest}"""))
        System.out.flush()
    }
    val input = System.`in`.buffered()
    while (true) {
        val message = JsonParser.parseString(readMessage(input) ?: return).asJsonObject
        val id = message["id"]
        when (message["method"].asString) {
            "exit" -> return
            "initialize" ->
                if (args[0] == "old") send(""""id":$id,"error":{"code":-32001,"message":"plugin and engine versions differ"}""")
                else send(""""id":$id,"result":{"protocol":$PROTOCOL_VERSION,"engine":"fake","capabilities":[]}""")
            "ping" -> if (args[0] != "hung") send(""""id":$id,"result":{}""")
            "$/cancelRequest" -> {
                val target = message.getAsJsonObject("params")["id"]
                send(""""id":$target,"error":{"code":$REQUEST_CANCELED,"message":"canceled"}""")
            }
            "work" -> if (args[0] == "slow") thread {
                send(""""method":"$/progress","params":{"id":$id,"message":"half way"}""")
                Thread.sleep(1500)
                send(""""id":$id,"result":"done"""")
            }
        }
    }
}

internal fun fakeEngine(dir: Path, mode: String): Path {
    val java = Path.of(System.getProperty("java.home"), "bin", "java")
    val script = dir.resolve("engine-$mode")
    Files.writeString(
        script,
        "#!/bin/sh\nexec '$java' -cp '${System.getProperty("java.class.path")}' com.buildaicontext.client.FakeEngineKt $mode\n",
    )
    script.toFile().setExecutable(true)
    return script
}
