package com.buildaicontext.engine

import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Test

class PackingTest {
    private fun items(weights: List<Int>) = weights.mapIndexed { i, w -> PackItem("f${i.toString().padStart(6, '0')}", w) }

    private fun check(weights: List<Int>, budget: Int, groups: Int) {
        val items = items(weights)
        val packed = packMembers(items, budget)
        assertEquals(groups, packed.size)
        assertTrue(packed.all { group -> group.sumOf { it.weight } <= budget })
        assertEquals(items, packed.flatten().sortedBy { it.path })
    }

    @Test
    fun groupsFitTheBudget() = check(List(40) { 100 + it * 37 }, 3000, 12)

    /** Placing the heaviest first into the tightest group needs three groups here; two are enough. */
    @Test
    fun repacksThreeGroupsIntoTwo() = check(listOf(38, 35, 35, 30, 30, 14, 14), 100, 2)

    @Test
    fun moreFilesThanTheStackHasFrames() = check(List(60_000) { 100 }, 2_000_000, 3)
}
