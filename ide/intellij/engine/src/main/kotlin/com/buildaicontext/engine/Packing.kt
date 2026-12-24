package com.buildaicontext.engine

/** One compressed archive member: its path and size in bytes. */
internal data class PackItem(val path: String, val weight: Int)

private const val MAX_SEARCH_NODES = 250_000

private val HEAVIEST_FIRST = compareByDescending<PackItem> { it.weight }.thenBy { it.path }

/**
 * Groups members into as few groups as fit [budget], then evens the groups out. The Kotlin side of
 * `crates/baic-core/src/packing.rs` and `write_bundles_and_manifest` in `writing.py`.
 */
internal fun packMembers(items: List<PackItem>, budget: Int): List<List<PackItem>> {
    var groups = mutableListOf<MutableList<PackItem>>()
    var sizes = mutableListOf<Int>()
    for (item in items.sortedWith(HEAVIEST_FIRST)) {
        // Best fit: the group left with the least room.
        val best = sizes.indices.filter { sizes[it].toLong() + item.weight <= budget }.maxByOrNull { sizes[it] }
        if (best == null) {
            groups.add(mutableListOf(item))
            sizes.add(item.weight)
        } else {
            groups[best].add(item)
            sizes[best] += item.weight
        }
    }
    while (groups.size > 2) {
        val bySize = groups.indices.sortedBy { sizes[it] }
        val (selected, repacked) = (3..minOf(groups.size, 5)).firstNotNullOfOrNull { window ->
            val selected = bySize.take(window)
            repackIntoOneFewer(selected.map { groups[it] }, budget)?.let { selected to it }
        } ?: break
        val next = (groups.indices - selected.toSet()).map { groups[it] } + repacked.map { it.toMutableList() }
        groups = next.toMutableList()
        sizes = next.map { group -> group.sumOf { it.weight } }.toMutableList()
    }
    while (groups.size > 1) {
        val light = groups.indices.minByOrNull { sizes[it] }!!
        val heavy = groups.indices.maxByOrNull { sizes[it] }!!
        val gap = sizes[heavy] - sizes[light]
        if (gap == 0 || groups[heavy].size < 2) break
        val pick = groups[heavy].indices.filter { groups[heavy][it].weight < gap }
            .minByOrNull { kotlin.math.abs(gap - 2L * groups[heavy][it].weight) } ?: break
        val item = groups[heavy].removeAt(pick)
        sizes[heavy] -= item.weight
        sizes[light] += item.weight
        groups[light].add(item)
    }
    return groups
}

/** Fits the members of [groups] into one group fewer, or returns null when no such grouping is found. */
private fun repackIntoOneFewer(groups: List<List<PackItem>>, capacity: Int): List<List<PackItem>>? {
    val count = groups.size - 1
    val sources = groups.flatten().sortedWith(HEAVIEST_FIRST)
    if (sources.sumOf { it.weight.toLong() } > count.toLong() * capacity || sources.first().weight > capacity) return null
    val found = searchPlacement(sources, count, capacity)
        ?: (if (count == 2) splitInTwo(sources, capacity) else null)
    return found?.filter { it.isNotEmpty() }
}

/** Bounded depth-first search. A loop, not recursion: an export can hold more files than the stack has frames. */
private fun searchPlacement(sources: List<PackItem>, count: Int, capacity: Int): List<List<PackItem>>? {
    val remaining = IntArray(count) { capacity }
    val choices = arrayOfNulls<IntArray>(sources.size) // groups worth trying for each member, tightest first
    val position = IntArray(sources.size)
    var index = 0
    var nodes = 0
    while (index < sources.size) {
        val weight = sources[index].weight
        if (choices[index] == null) {
            if (++nodes > MAX_SEARCH_NODES) return null
            // Groups with equal room are interchangeable.
            choices[index] = remaining.indices.filter { remaining[it] >= weight }
                .sortedBy { remaining[it] }.distinctBy { remaining[it] }.toIntArray()
            position[index] = 0
        }
        val options = choices[index]!!
        if (position[index] < options.size) {
            remaining[options[position[index]]] -= weight
            index++
            continue
        }
        choices[index] = null
        if (--index < 0) return null
        remaining[choices[index]!![position[index]]] += sources[index].weight
        position[index]++
    }
    return List(count) { group -> sources.filterIndexed { i, _ -> choices[i]!![position[i]] == group } }
}

/** Two groups: a subset sum over sizes rounded up to coarse units, as near an even split as fits. */
private fun splitInTwo(sources: List<PackItem>, capacity: Int): List<List<PackItem>>? {
    for (quantum in intArrayOf(1024, 256)) {
        val units = capacity / quantum
        val scaled = sources.map { (it.weight + quantum - 1) / quantum }
        val total = scaled.sum()
        if (total > 2 * units) continue
        // For each reachable sum, the member that first reached it; that is enough to walk the choice back.
        val reachedBy = IntArray(units + 1) { -1 }
        var reachable = java.math.BigInteger.ONE
        val mask = java.math.BigInteger.ONE.shiftLeft(units + 1).subtract(java.math.BigInteger.ONE)
        for ((index, weight) in scaled.withIndex()) {
            val added = reachable.shiftLeft(weight).and(mask).andNot(reachable)
            for (sum in java.util.BitSet.valueOf(added.toByteArray().reversedArray()).stream()) reachedBy[sum] = index
            reachable = reachable.or(added)
        }
        var sum = (maxOf(total - units, 0)..units).filter { reachable.testBit(it) }
            .minByOrNull { kotlin.math.abs(total / 2 - it) } ?: continue
        val first = mutableSetOf<Int>()
        while (sum > 0) {
            val index = reachedBy[sum]
            first.add(index)
            sum -= scaled[index]
        }
        val (one, two) = sources.withIndex().partition { it.index in first }
        if (one.isNotEmpty() && two.isNotEmpty()) return listOf(one.map { it.value }, two.map { it.value })
    }
    return null
}
