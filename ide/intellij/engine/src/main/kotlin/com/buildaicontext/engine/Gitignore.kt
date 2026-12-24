package com.buildaicontext.engine

import java.nio.file.Files
import java.nio.file.Path

private val LEGACY_PATTERNS = setOf(
    "exported_sources**",
    "exported_sources*",
    "exported_sources*/",
    "*_file_tree_*.txt",
    "*_code_graph_*.txt",
    "*_code_graph_*.json",
    ".gapply-logs",
    ".gapply-logs*",
    "git_commit_exports",
    "git_commit_exports/",
)

// Match the CLI: leave a missing .gitignore alone, and collapse legacy output rules into one .gen_files rule.
@Suppress("UNUSED_PARAMETER")
fun updateGitignore(root: String, filetreeName: String = "") {
    val gitignorePath = Path.of(root).resolve(".gitignore")
    // Never write through a link: its target may be outside the project.
    if (Files.isSymbolicLink(gitignorePath) || !Files.isRegularFile(gitignorePath)) return

    val original = Files.readString(gitignorePath)
    val lines = splitLines(original).filter { it.trim() !in LEGACY_PATTERNS }.toMutableList()
    val generatedPattern = "$GENERATED_FILES_DIR/**"
    if (lines.none { it.trim() == generatedPattern }) {
        if (lines.isNotEmpty() && lines.last().isNotBlank()) lines.add("")
        lines.add("# Generated files created by build")
        lines.add(generatedPattern)
    }
    val updated = lines.joinToString("\n") + "\n"
    if (updated != original) Files.writeString(gitignorePath, updated)
}
