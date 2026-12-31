package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class GitIgnoreDirectoryRuleTest {
    @Test
    fun barePatternIgnoresEverythingUnderAMatchingDirectory() {
        val rules = GitIgnoreTree(mapOf("" to listOf(GitIgnore(".claude\nbuild/\n"))))
        assertTrue(rules.ignores(".claude"))
        assertTrue(rules.ignores(".claude/launch.json"))
        assertTrue(rules.ignores("nested/.claude/settings.local.json"))
        assertTrue(rules.ignores("build/out.txt"))
        assertFalse(rules.ignores("claude/launch.json"))
        assertFalse(rules.ignores("docs/.claude.md"))
    }
}
