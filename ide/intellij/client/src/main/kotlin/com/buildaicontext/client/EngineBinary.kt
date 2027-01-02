package com.buildaicontext.client

import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.StandardCopyOption.ATOMIC_MOVE
import java.nio.file.StandardCopyOption.REPLACE_EXISTING
import java.security.MessageDigest

/** The `bin/` folder name for a platform; the names match ide/scripts/engine_layout.py. */
fun engineKey(os: String = System.getProperty("os.name"), arch: String = System.getProperty("os.arch")): String {
    val system = when {
        os.startsWith("Windows") -> "windows"
        os.startsWith("Mac") -> "darwin"
        else -> os.lowercase()
    }
    val machine = when (arch.lowercase()) {
        "amd64", "x86_64" -> "x64"
        "aarch64" -> "arm64"
        else -> arch.lowercase()
    }
    return "$system-$machine"
}

private fun sha256(path: Path): String =
    MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(path)).joinToString("") { "%02x".format(it) }

/** Drop the copies earlier versions left. A copy another IDE still runs may stay; the next start tries again. */
private fun removeOtherVersions(folder: Path, version: String) {
    val others = Files.list(folder).use { names -> names.filter { it.fileName.toString() != version }.toList() }
    others.forEach { it.toFile().deleteRecursively() }
}

/**
 * Check the packaged engine against `SHA256SUMS` in [bin] and copy it to a folder named for this plugin version.
 * The copy keeps a plugin update from replacing a running program, and restores the exec bit a zip drops.
 */
fun installEngine(bin: Path, storage: Path, version: String, key: String = engineKey()): Path {
    val name = if (key.startsWith("windows-")) "baic.exe" else "baic"
    val packaged = bin.resolve(key).resolve(name)
    val sums = bin.resolve("SHA256SUMS")
    check(Files.isRegularFile(packaged) && Files.isRegularFile(sums)) {
        "Build AI Context does not support this platform yet ($key)."
    }
    val expected = Files.readAllLines(sums).map { it.trim().split("  ") }.find { it.getOrNull(1) == "$key/$name" }?.first()
    check(expected != null && sha256(packaged) == expected) {
        "The Build AI Context engine is damaged. Reinstall the plugin."
    }
    val engines = storage.resolve("engine")
    val folder = engines.resolve(version).resolve(key)
    val target = folder.resolve(name)
    if (!Files.exists(target) || sha256(target) != expected) {
        Files.createDirectories(folder)
        val partial = folder.resolve("$name.${ProcessHandle.current().pid()}.partial")
        try {
            Files.copy(packaged, partial, REPLACE_EXISTING)
            Files.move(partial, target, REPLACE_EXISTING, ATOMIC_MOVE)
        } finally {
            Files.deleteIfExists(partial)
        }
    }
    removeOtherVersions(engines, version)
    if (!key.startsWith("windows-")) target.toFile().setExecutable(true, false)
    return target
}
