package com.buildaicontext.client

import com.buildaicontext.protocol.ExportParams
import com.buildaicontext.protocol.OpenParams
import java.nio.file.Files
import java.nio.file.Path

internal val workspaces: Path = Path.of(System.getProperty("baic.testdata"), "workspaces")
internal val smallPy: String = workspaces.resolve("small-py").toString()

internal fun engineProgram(): Path {
    val program = System.getProperty("baic.engine").orEmpty()
    check(program.isNotEmpty()) { "Build the engine first: cargo build -p baic" }
    return Path.of(program)
}

internal fun scanOptions(excludePaths: String = "", transport: String = "tar-gz") =
    OpenParams("", false, "", emptyList(), "", excludePaths, transport, false)

internal fun exportOptions(outputDir: String, transport: String = "tar-gz", redact: Boolean = false) = ExportParams(
    "", outputDir, transport, noSplit = false, redact, forceBundle = false, "include", task = "",
    projectOverview = false, graph = "", includeSecretFiles = false, updateGitignore = false,
)

internal fun WorkspaceSession.files(checkedOnly: Boolean = false): List<String> =
    rows.rows.filter { !it.folder && (!checkedOnly || it.checked) }.map { it.relPath }

internal fun Path.write(vararg files: Pair<String, String>): Path {
    for ((name, text) in files) {
        val file = resolve(name)
        Files.createDirectories(file.parent)
        Files.writeString(file, text)
    }
    return this
}

/** Every file below a folder with its bytes as text. */
internal fun Path.tree(): Map<String, String> = Files.walk(this).use { walk ->
    walk.filter { Files.isRegularFile(it) }.toList()
        .associate { relativize(it).toString().replace('\\', '/') to Files.readAllBytes(it).toString(Charsets.ISO_8859_1) }
}.toSortedMap()
