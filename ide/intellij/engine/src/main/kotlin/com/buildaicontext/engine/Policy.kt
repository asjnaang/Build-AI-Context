package com.buildaicontext.engine

import java.nio.charset.StandardCharsets
import java.nio.file.Files
import java.nio.file.Path

private var cached: EnginePolicy? = null

fun loadPolicy(): EnginePolicy {
    cached?.let { return it }
    val text = readPolicyText()
    val raw = Json.parse(text).asMap()
    val policy = EnginePolicy(
        bundleMaxLines = raw.intVal("bundleMaxLines"),
        largeFileWarnLines = raw.intVal("largeFileWarnLines"),
        largeFileSkipLines = raw.intVal("largeFileSkipLines"),
        textEncoding = raw.strVal("textEncoding"),
        defaultOutputDir = raw.strVal("defaultOutputDir"),
        categoryExtensions = raw.strToStrList("categoryExtensions"),
        categoryAliases = raw.strToStr("categoryAliases"),
        categoryDescriptions = raw.strToStr("categoryDescriptions"),
        specialFilenames = raw.strList("specialFilenames"),
        defaultExcludedDirs = raw.strList("defaultExcludedDirs"),
        excludedDirsWhen = raw["excludedDirsWhen"].asMap().let { rules -> rules.keys.associateWith { rules.strToStrList(it) } },
        defaultExcludedPrefixes = raw.strList("defaultExcludedPrefixes"),
        extraExcludedPatterns = raw.strList("extraExcludedPatterns"),
        defaultSecretPatterns = raw.strList("defaultSecretPatterns"),
        textSecretPatterns = raw.strList("textSecretPatterns"),
        redactionMark = raw.strVal("redactionMark"),
    )
    cached = policy
    return policy
}

fun loadPromptMd(transport: String = "text", task: String? = null): String {
    return applyTask(readPrompt(if (transport == "tar-gz") "baic_prompt_gzip.md" else "baic_prompt_text.md"), task)
}

/** The prompt for a filetree or code graph written as parts, with the list of its files. */
internal fun loadPartsPrompt(listing: String, task: String?): String =
    applyTask(readPrompt("baic_prompt_parts.md").replaceFirst("[FILES]", listing), task)

private fun readPrompt(name: String): String {
    val stream = EnginePolicy::class.java.getResourceAsStream("/$name")
    if (stream != null) {
        return stream.bufferedReader(StandardCharsets.UTF_8).use { it.readText() }
    }
    var dir = Path.of(System.getProperty("user.dir")).toAbsolutePath()
    while (true) {
        val candidate = dir.resolve("prompts").resolve(name)
        if (Files.isRegularFile(candidate)) return Files.readString(candidate)
        dir = dir.parent ?: break
    }
    error("Bundled prompt is missing: $name")
}

private fun applyTask(prompt: String, task: String?): String =
    if (task == null) prompt else prompt.replace("[PASTE THE SPECIFIC FEATURE / BUGFIX / REFACTOR REQUEST HERE]", task)

private fun readPolicyText(): String {
    val stream = EnginePolicy::class.java.getResourceAsStream("/policy.json")
    if (stream != null) {
        return stream.bufferedReader(StandardCharsets.UTF_8).use { it.readText() }
    }
    System.getProperty("baic.policy")?.let { path ->
        val p = Path.of(path)
        if (Files.isRegularFile(p)) return Files.readString(p)
    }
    var dir = Path.of(System.getProperty("user.dir")).toAbsolutePath()
    while (true) {
        val candidate = dir.resolve("ide/policy/policy.json")
        if (Files.isRegularFile(candidate)) return Files.readString(candidate)
        dir = dir.parent ?: break
    }
    error("policy.json not found on classpath or under ide/policy/")
}

@Suppress("UNCHECKED_CAST")
private fun Any?.asMap(): Map<String, Any?> = this as Map<String, Any?>
