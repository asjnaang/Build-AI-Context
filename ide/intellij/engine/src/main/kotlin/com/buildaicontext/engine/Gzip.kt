package com.buildaicontext.engine

import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.nio.file.Files
import java.nio.file.Path
import java.nio.file.attribute.PosixFilePermission
import java.security.MessageDigest
import java.util.zip.GZIPInputStream
import java.util.zip.GZIPOutputStream
import java.util.Base64

class RestoreError(message: String) : RuntimeException(message)

data class GzipSource(
    val relPath: String,
    val category: String,
    val sizeBytes: Long,
    val sha256: String,
    val data: ByteArray,
    val mode: Int,
    val encoding: String,
)

data class GzipWriteResult(
    val payloadPaths: List<String>,
    val payloadRecords: List<Map<String, Any?>>,
    val archiveEntries: List<Map<String, Any?>>,
    val logicalPaths: List<String>,
    val reassembly: List<Map<String, Any?>>,
    val autoSplit: Boolean = false,
)

/** A single payload over this size is written as split parts even when split is off (CLI sizecap.MAX_OUTPUT_BYTES). */
const val MAX_OUTPUT_BYTES = 19_700_000

private const val BLOCK = 512

private fun sha256(data: ByteArray): String {
    val digest = MessageDigest.getInstance("SHA-256").digest(data)
    return digest.joinToString("") { b -> "%02x".format(b) }
}

private fun octal(value: Int, width: Int): ByteArray {
    val body = value.toString(8).padStart(width - 1, '0')
    return (body + "\u0000").toByteArray(Charsets.US_ASCII)
}

private fun splitName(name: String): Pair<String, String> {
    if (name.length <= 100) return name to ""
    for (i in name.length - 1 downTo 0) {
        if (name[i] != '/') continue
        val prefix = name.substring(0, i)
        val base = name.substring(i + 1)
        if (base.length in 1..100 && prefix.length <= 155) return base to prefix
    }
    throw IllegalArgumentException("path too long for ustar: $name")
}

private fun tarHeader(path: String, size: Int, mode: Int): ByteArray {
    val header = ByteArray(BLOCK)
    val (name, prefix) = splitName(path)
    name.toByteArray(Charsets.UTF_8).copyInto(header, 0, 0, minOf(name.length, 100))
    octal(mode and 511, 8).copyInto(header, 100)
    octal(0, 8).copyInto(header, 108)
    octal(0, 8).copyInto(header, 116)
    octal(size, 12).copyInto(header, 124)
    octal(0, 12).copyInto(header, 136)
    "        ".toByteArray(Charsets.US_ASCII).copyInto(header, 148)
    header[156] = '0'.code.toByte()
    "ustar\u0000".toByteArray(Charsets.US_ASCII).copyInto(header, 257)
    "00".toByteArray(Charsets.US_ASCII).copyInto(header, 263)
    if (prefix.isNotEmpty()) prefix.toByteArray(Charsets.UTF_8).copyInto(header, 345, 0, minOf(prefix.length, 155))
    var sum = 0
    for (b in header) sum += b.toInt() and 0xFF
    (sum.toString(8).padStart(6, '0') + "\u0000 ").toByteArray(Charsets.US_ASCII).copyInto(header, 148)
    return header
}

fun packUstar(entries: List<GzipSource>): ByteArray {
    val out = ByteArrayOutputStream()
    for (entry in entries.sortedBy { it.relPath }) {
        out.write(tarHeader(entry.relPath, entry.data.size, entry.mode))
        out.write(entry.data)
        val pad = (BLOCK - (entry.data.size % BLOCK)) % BLOCK
        if (pad > 0) out.write(ByteArray(pad))
    }
    out.write(ByteArray(BLOCK * 2))
    return out.toByteArray()
}

fun gzipBytes(data: ByteArray): ByteArray {
    val out = ByteArrayOutputStream()
    GZIPOutputStream(out).use { it.write(data) }
    return out.toByteArray()
}

fun gunzipBytes(data: ByteArray): ByteArray {
    return GZIPInputStream(ByteArrayInputStream(data)).use { it.readBytes() }
}

fun encodePayload(archiveName: String, archiveBytes: ByteArray): Pair<ByteArray, ByteArray> {
    val body = Base64.getEncoder().encode(archiveBytes)
    val wrapped = ByteArrayOutputStream()
    var i = 0
    while (i < body.size) {
        if (i > 0) wrapped.write('\n'.code)
        val end = minOf(i + 76, body.size)
        wrapped.write(body, i, end - i)
        i = end
    }
    val header = (
        "BAIC-ENCODED-CONTEXT-V1\n" +
            "archive-name: $archiveName\n" +
            "content-format: tar+gzip\n" +
            "transport-encoding: base64\n" +
            "archive-size-bytes: ${archiveBytes.size}\n" +
            "archive-sha256: ${sha256(archiveBytes)}\n" +
            "base64-body-size-bytes: ${body.size}\n" +
            "base64-body-sha256: ${sha256(body)}\n\n"
        ).toByteArray(Charsets.US_ASCII)
    return header + wrapped.toByteArray() + "\n".toByteArray(Charsets.US_ASCII) to body
}

/** The path a PAX extended header gives the next member; the CLI writes one for long or non-ASCII names. */
private fun paxPath(data: ByteArray): String? {
    var path: String? = null
    var offset = 0
    while (offset < data.size) {
        var space = offset
        while (space < data.size && data[space] != ' '.code.toByte()) space++
        val length = String(data, offset, space - offset, Charsets.US_ASCII).toIntOrNull() ?: 0
        require(length > space - offset + 1 && offset + length <= data.size) { "Invalid PAX header" }
        val record = String(data, space + 1, offset + length - space - 2, Charsets.UTF_8)
        if (record.startsWith("path=")) path = record.removePrefix("path=")
        offset += length
    }
    return path
}

fun unpackUstar(archive: ByteArray): List<Pair<String, ByteArray>> {
    val out = ArrayList<Pair<String, ByteArray>>()
    var offset = 0
    var longPath: String? = null
    fun cString(start: Int, width: Int): String {
        val slice = archive.copyOfRange(start, start + width)
        val end = slice.indexOf(0)
        return String(if (end < 0) slice else slice.copyOf(end), Charsets.UTF_8)
    }
    fun octalAt(start: Int, width: Int): Int {
        val raw = cString(start, width).trim()
        if (raw.isEmpty()) return 0
        return raw.toInt(8)
    }
    while (offset + BLOCK <= archive.size) {
        val zero = archive.copyOfRange(offset, offset + BLOCK).all { it == 0.toByte() }
        if (zero) break
        val name = cString(offset, 100)
        val prefix = cString(offset + 345, 155)
        val path = longPath ?: if (prefix.isEmpty()) name else "$prefix/$name"
        val size = octalAt(offset + 124, 12)
        val type = archive[offset + 156]
        offset += BLOCK
        val data = archive.copyOfRange(offset, offset + size)
        val pad = (BLOCK - (size % BLOCK)) % BLOCK
        offset += size + pad
        longPath = if (type == 'x'.code.toByte()) paxPath(data) else null
        if (type == 0.toByte() || type == '0'.code.toByte()) out.add(path to data)
    }
    return out
}

fun writeGzipExport(
    outputDir: Path,
    folderName: String,
    timestamp: String,
    sources: List<GzipSource>,
    split: Boolean = false,
    payloadLimit: Int = 19_900_000,
    isCanceled: (() -> Boolean)? = null,
    maxOutputBytes: Int = MAX_OUTPUT_BYTES,
): GzipWriteResult {
    val ordered = sources.sortedBy { it.relPath }
    if (isCanceled?.invoke() == true) throw EngineCanceled()
    var single = if (split) null else gzipBytes(packUstar(ordered))
    val autoSplit = single?.let {
        encodePayload("${folderName}_context_${timestamp}.tar.gz", it).first.size > maxOutputBytes
    } ?: false
    if (autoSplit) single = null // free the probe before packing the parts
    val splitting = split || autoSplit
    val reassembly = mutableListOf<Map<String, Any?>>()
    val parts = mutableListOf<Pair<List<GzipSource>, ByteArray>>()
    val usedNames = ordered.mapTo(mutableSetOf()) { it.relPath }
    val probe = "${folderName}_context_part_9999999999_of_9999999999_${timestamp}.tar.gz"

    fun collect(group: List<GzipSource>) {
        if (isCanceled?.invoke() == true) throw EngineCanceled()
        val archive = gzipBytes(packUstar(group))
        if (encodePayload(probe, archive).first.size <= payloadLimit) {
            parts.add(group to archive)
            return
        }
        if (group.size > 1) {
            val middle = group.size / 2
            collect(group.subList(0, middle))
            collect(group.subList(middle, group.size))
            return
        }
        val source = group.single()
        val chunkSize = payloadLimit / 4
        if (chunkSize < 1 || source.data.size <= chunkSize) {
            throw IllegalArgumentException("File cannot fit in a gzip payload: ${source.relPath}")
        }
        val key = sha256(source.relPath.toByteArray(Charsets.UTF_8))
        val pieces = source.data.indices.step(chunkSize).mapIndexed { index, offset ->
            var name = ".baic-file-parts/$key/$index.part"
            while (!usedNames.add(name)) name += ".part"
            val bytes = source.data.copyOfRange(offset, minOf(offset + chunkSize, source.data.size))
            source.copy(relPath = name, sizeBytes = bytes.size.toLong(), sha256 = sha256(bytes), data = bytes)
        }
        reassembly.add(mapOf(
            "path" to source.relPath, "size_bytes" to source.sizeBytes, "sha256" to source.sha256,
            "mode" to source.mode, "members" to pieces.map { it.relPath },
        ))
        collect(pieces)
    }

    // Limit the amount of raw data passed to an individual compression call.
    val whole = single
    if (whole != null) {
        parts.add(ordered to whole)
    } else if (ordered.size > 1 && ordered.sumOf { it.sizeBytes } > payloadLimit * 4L) {
        var start = 0
        var bytes = 0L
        for ((index, source) in ordered.withIndex()) {
            if (index > start && bytes + source.sizeBytes > payloadLimit * 4L) {
                collect(ordered.subList(start, index))
                start = index
                bytes = 0
            }
            bytes += source.sizeBytes
        }
        collect(ordered.subList(start, ordered.size))
    } else {
        collect(ordered)
    }
    val paths = mutableListOf<String>()
    val records = mutableListOf<Map<String, Any?>>()
    val entries = mutableListOf<Map<String, Any?>>()
    for ((index, part) in parts.withIndex()) {
        if (isCanceled?.invoke() == true) throw EngineCanceled()
        val (files, archive) = part
        val number = index + 1
        val suffix = if (!splitting) "" else
            "_part_${number.toString().padStart(3, '0')}_of_${parts.size.toString().padStart(3, '0')}"
        val archiveName = "${folderName}_context${suffix}_${timestamp}.tar.gz"
        val path = outputDir.resolve("${folderName}_payload${suffix}_${timestamp}.txt")
        val (payload, body) = encodePayload(archiveName, archive)
        check(!splitting || payload.size <= payloadLimit)
        Files.write(path, payload)
        paths.add(path.toString())
        records.add(linkedMapOf(
            "part" to number, "part_count" to parts.size, "payload" to path.fileName.toString(),
            "payload_size_bytes" to payload.size, "payload_sha256" to sha256(payload),
            "base64_body_size_bytes" to body.size, "base64_body_sha256" to sha256(body),
            "archive_name" to archiveName, "archive_size_bytes" to archive.size,
            "archive_sha256" to sha256(archive),
        ))
        entries.addAll(files.map { source ->
            linkedMapOf<String, Any?>(
                "path" to source.relPath, "category" to source.category,
                "size_bytes" to source.sizeBytes, "sha256" to source.sha256,
            ).apply {
                if (source.encoding != "text") put("content_kind", "binary")
                if (source.mode != 420) put("mode", source.mode)
                if (splitting) put("payload_part", number)
            }
        })
    }
    return GzipWriteResult(paths, records, entries, ordered.map { it.relPath }, reassembly, autoSplit)
}

fun restoreExport(source: Path, output: Path, force: Boolean = false): Pair<Path, Int> {
    val manifestPath = if (Files.isRegularFile(source)) {
        source
    } else {
        val manifests = Files.newDirectoryStream(source, "*_manifest_*.json").use { it.toList() }.sorted()
        if (manifests.size != 1) throw RestoreError("Expected exactly one manifest in $source; found ${manifests.size}")
        manifests[0]
    }
    val manifest = (Json.parse(Files.readString(manifestPath)) as? Map<*, *>)
        ?: throw RestoreError("Invalid manifest")
    val transport = manifest["transport"] as? Map<*, *> ?: emptyMap<Any, Any>()
    if (transport["format"] != "tar+gzip+base64") {
        throw RestoreError("Only tar+gzip+base64 exports can be restored byte-for-byte")
    }
    val entries = restoreRecords(manifest["archive_entries"])
    val expected = entries.associateBy { restorePath(it["path"]) }
    if (expected.isEmpty() || expected.size != entries.size) {
        throw RestoreError("Manifest has no archive entries or contains duplicate paths")
    }
    val payloads = restoreRecords(transport["payloads"]).ifEmpty { listOf(transport) }
        .sortedBy { (it["part"] as? Number)?.toInt() ?: 1 }
    val physical = linkedMapOf<String, ByteArray>()
    for ((index, record) in payloads.withIndex()) {
        if (((record["part"] as? Number)?.toInt() ?: 1) != index + 1 ||
            ((record["part_count"] as? Number)?.toInt() ?: payloads.size) != payloads.size) {
            throw RestoreError("Manifest payload parts are inconsistent")
        }
        val payloadName = restorePath(record["payload"])
        if ('/' in payloadName) throw RestoreError("Invalid payload filename")
        val payload = Files.readAllBytes(manifestPath.resolveSibling(payloadName))
        checkRestoreDigest(payload, record, "payload")
        val text = payload.toString(Charsets.US_ASCII)
        val separator = text.indexOf("\n\n")
        if (!text.startsWith("BAIC-ENCODED-CONTEXT-V1\n") || separator < 0) {
            throw RestoreError("Invalid payload header")
        }
        val body = text.substring(separator + 2).filterNot(Char::isWhitespace)
        checkRestoreDigest(body.toByteArray(Charsets.US_ASCII), record, "base64_body")
        val encodedArchive = try {
            Base64.getDecoder().decode(body)
        } catch (_: IllegalArgumentException) {
            throw RestoreError("Invalid Base64 body")
        }
        checkRestoreDigest(encodedArchive, record, "archive")
        val part = mutableSetOf<String>()
        for ((rawName, bytes) in unpackUstar(gunzipBytes(encodedArchive))) {
            val name = restorePath(rawName)
            val entry = expected[name] ?: throw RestoreError("Unexpected archive member: $name")
            if (name in physical) throw RestoreError("Duplicate archive member: $name")
            checkRestoreDigest(bytes, entry)
            physical[name] = bytes
            part.add(name)
        }
        // Manifests before schema 6 also list each payload's paths.
        val declared = record["entries"] as? List<*>
        if (declared != null && (declared.size != part.size || declared.map(::restorePath).toSet() != part)) {
            throw RestoreError("Payload path-set mismatch")
        }
    }
    if (physical.keys != expected.keys) throw RestoreError("Archive path-set mismatch")

    val consumed = mutableSetOf<String>()
    val restored = linkedMapOf<String, ByteArray>()
    val modes = expected.mapValues { (it.value["mode"] as? Number)?.toInt() ?: 420 }.toMutableMap()
    for (record in restoreRecords(transport["reassembly"])) {
        val name = restorePath(record["path"])
        val members = record["members"] as? List<*> ?: throw RestoreError("Missing reassembly members")
        if (members.isEmpty() || name in restored) throw RestoreError("Invalid reassembly record")
        val contents = ByteArrayOutputStream()
        for (rawMember in members) {
            val member = restorePath(rawMember)
            if (!consumed.add(member)) throw RestoreError("Duplicate reassembly member")
            contents.write(physical[member] ?: throw RestoreError("Missing reassembly member"))
        }
        val bytes = contents.toByteArray()
        checkRestoreDigest(bytes, record)
        restored[name] = bytes
        modes[name] = (record["mode"] as? Number)?.toInt() ?: 420
    }
    for ((name, bytes) in physical) {
        if (name in consumed) continue
        if (restored.putIfAbsent(name, bytes) != null) throw RestoreError("Duplicate restored file")
    }

    val requested = output.toAbsolutePath().normalize()
    Files.createDirectories(requested.parent ?: throw RestoreError("Invalid restore destination"))
    val destination = requested.parent.toRealPath().resolve(requested.fileName)
    val sourceDirectory = manifestPath.toRealPath().parent
    if (sourceDirectory.startsWith(destination) || Files.isSymbolicLink(destination)) {
        throw RestoreError("Restore destination overlaps the source or is a symbolic link")
    }
    val staging = Files.createTempDirectory(destination.parent, ".baic-restore-")
    val backup = staging.resolve("previous")
    var committed = false
    try {
        val next = Files.createDirectory(staging.resolve("files"))
        val posix = Files.getFileStore(next).supportsFileAttributeView("posix")
        for ((name, bytes) in restored) {
            val target = next.resolve(name)
            Files.createDirectories(target.parent)
            Files.write(target, bytes)
            if (posix) {
                val mode = modes.getValue(name)
                Files.setPosixFilePermissions(target, PosixFilePermission.entries.filterIndexed { index, _ ->
                    mode and (1 shl (8 - index)) != 0
                }.toSet())
            }
        }
        if (Files.exists(destination, java.nio.file.LinkOption.NOFOLLOW_LINKS)) {
            val occupied = !Files.isDirectory(destination) ||
                Files.list(destination).use { it.findAny().isPresent }
            if (!force && occupied) throw RestoreError("Output is not empty: $destination")
            Files.move(destination, backup)
        }
        try {
            Files.move(next, destination)
            committed = true
        } catch (error: java.io.IOException) {
            if (Files.exists(backup)) {
                try {
                    Files.move(backup, destination)
                } catch (rollback: java.io.IOException) {
                    error.addSuppressed(rollback)
                }
            }
            throw error
        }
    } finally {
        if (committed || !Files.exists(backup)) staging.toFile().deleteRecursively()
    }
    return destination to restored.size
}

private fun restoreRecords(value: Any?): List<Map<*, *>> {
    if (value == null) return emptyList()
    val records = value as? List<*> ?: throw RestoreError("Invalid manifest records")
    return records.map { it as? Map<*, *> ?: throw RestoreError("Invalid manifest record") }
}

private fun restorePath(value: Any?): String {
    val name = value as? String ?: throw RestoreError("Missing archive path")
    if (name.split('/').any { it.isEmpty() || it == "." || it == ".." } ||
        '\\' in name || ':' in name || '\u0000' in name) {
        throw RestoreError("Invalid archive path")
    }
    return name
}

private fun checkRestoreDigest(bytes: ByteArray, record: Map<*, *>, prefix: String = "") {
    val key = if (prefix.isEmpty()) "" else "${prefix}_"
    if (bytes.size.toLong() != (record["${key}size_bytes"] as? Number)?.toLong() ||
        sha256(bytes) != record["${key}sha256"]) {
        throw RestoreError("Size or SHA-256 mismatch in ${prefix.ifEmpty { "archive entry" }}")
    }
}
