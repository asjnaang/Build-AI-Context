package com.buildaicontext.client

import com.buildaicontext.protocol.ArtifactParams
import com.buildaicontext.protocol.ArtifactResult
import com.buildaicontext.protocol.CheckedParams
import com.buildaicontext.protocol.ExportParams
import com.buildaicontext.protocol.ExportResult
import com.buildaicontext.protocol.FilterParams
import com.buildaicontext.protocol.FormatParams
import com.buildaicontext.protocol.OpenParams
import com.buildaicontext.protocol.RestoreParams
import com.buildaicontext.protocol.RestoreResult
import com.buildaicontext.protocol.Rows
import com.buildaicontext.protocol.RowsParams
import com.buildaicontext.protocol.SearchParams
import com.buildaicontext.protocol.SessionCounts
import com.buildaicontext.protocol.ToggleParams

/** Rows the panel holds at once; the engine returns at most this many. */
const val ROW_WINDOW = 200

/**
 * The panel's link to the engine. The engine holds the catalog and which files are checked; this keeps what the
 * user typed, so a restarted engine can be brought back to the same filters.
 *
 * Every call blocks and runs alone, in the order the calls arrive. To replace a scan, cancel it and open again.
 */
class WorkspaceSession(private val engine: Engine, val root: String, maxFileLines: Int = 3000) {
    @Volatile var counts: SessionCounts? = null
        private set
    @Volatile var rows: Rows = NO_ROWS
        private set
    @Volatile var filters = FilterParams(root, emptyList(), false, "", "", "", maxFileLines.toUInt())
        private set
    @Volatile var search = ""
        private set
    @Volatile var format = ""
        private set

    /** Folders the user opened or closed since the search or format last changed. */
    private val toggled = linkedSetOf<String>()
    private var rowOffset = 0
    private var options: OpenParams? = null
    private var restarted = false

    /** Scan the folder. [keepChecks] keeps ticked and unticked files, for options that do not change the list. */
    @Synchronized
    fun open(options: OpenParams, keepChecks: Boolean = false, request: RequestOptions = RequestOptions()) {
        restarted = false
        val wanted = options.copy(root = root, keepSelection = keepChecks && counts != null)
        var opened = recovering({}) { openEngine(wanted, request) }
        if (!wanted.keepSelection || restarted) opened = restore()
        this.options = wanted
        counts = opened
        loadRows()
    }

    @Synchronized
    fun applyFilters(change: FilterParams) {
        val previous = filters
        filters = change.copy(root = root)
        try {
            update("session/setFilters", filters)
        } catch (error: EngineError) {
            if (error.code != NO_SESSION) filters = previous
            throw error
        }
    }

    @Synchronized
    fun setSearch(text: String) {
        search = text
        resetTree()
        update("session/setSearch", SearchParams(root, text))
    }

    @Synchronized
    fun setFormat(format: String) {
        this.format = format
        resetTree()
        update("session/setFormat", FormatParams(root, format))
    }

    @Synchronized
    fun toggleFile(relPath: String, checked: Boolean) = update("session/toggleFile", ToggleParams(root, relPath, checked))

    @Synchronized
    fun setVisibleChecked(checked: Boolean) = update("session/setVisibleChecked", CheckedParams(root, checked))

    @Synchronized
    fun toggleCategory(category: String) {
        val known = counts ?: return
        val current = if (filters.categoriesConstrained) filters.categories else known.categories.map { it.name }
        val categories = if (category in current) current - category else current + category
        applyFilters(filters.copy(categories = categories, categoriesConstrained = true))
    }

    fun categoryChecked(category: String): Boolean = filters.run { !categoriesConstrained || category in categories }

    @Synchronized
    fun addPath(relPath: String) {
        val paths = filters.paths.split(',', ';', '\n').map { it.trim() }.filter { it.isNotEmpty() }
        if (relPath !in paths) applyFilters(filters.copy(paths = (paths + relPath).joinToString(", ")))
    }

    @Synchronized
    fun toggleFolder(relPath: String) {
        if (!toggled.remove(relPath)) toggled.add(relPath)
        loadRows()
    }

    /** Load the rows from the one the user scrolled to. */
    @Synchronized
    fun showRows(offset: Int) {
        rowOffset = offset.coerceAtLeast(0)
        loadRows()
    }

    @Synchronized
    fun export(params: ExportParams, request: RequestOptions = RequestOptions()): ExportResult =
        call("session/export", params.copy(root = root), ExportResult::class.java, request)

    @Synchronized
    fun writeTree(noSplit: Boolean, updateGitignore: Boolean): ArtifactResult =
        call("session/writeTree", ArtifactParams(root, "txt", noSplit, updateGitignore), ArtifactResult::class.java)

    @Synchronized
    fun writeGraph(format: String, noSplit: Boolean, updateGitignore: Boolean): ArtifactResult =
        call("session/writeGraph", ArtifactParams(root, format, noSplit, updateGitignore), ArtifactResult::class.java)

    private fun resetTree() {
        toggled.clear()
        rowOffset = 0
    }

    /** Before the first scan there is nothing to tell the engine; the scan sends what was typed. */
    private fun update(method: String, params: Any) {
        if (counts == null) return
        counts = call(method, params, SessionCounts::class.java)
        loadRows()
    }

    private fun loadRows() {
        if (counts == null) return
        fun load() = call(
            "session/rows",
            RowsParams(root, rowOffset.toUInt(), ROW_WINDOW.toUInt(), toggled.toList()),
            Rows::class.java,
        )
        var loaded = load()
        if (loaded.rows.isEmpty() && loaded.total > 0u) {
            rowOffset = (loaded.total.toInt() - ROW_WINDOW).coerceAtLeast(0)
            loaded = load()
        }
        rows = loaded
    }

    private fun openEngine(options: OpenParams, request: RequestOptions = RequestOptions()): SessionCounts =
        engine.request("session/open", options, SessionCounts::class.java, request)

    /** Give a new engine session the filters, the search and the format. */
    private fun restore(): SessionCounts {
        engine.request("session/setFilters", filters, SessionCounts::class.java)
        engine.request("session/setSearch", SearchParams(root, search), SessionCounts::class.java)
        return engine.request("session/setFormat", FormatParams(root, format), SessionCounts::class.java)
    }

    private fun <T> call(method: String, params: Any, type: Class<T>, request: RequestOptions = RequestOptions()): T =
        recovering({
            options?.let {
                openEngine(it.copy(keepSelection = false))
                counts = restore()
            }
        }) { engine.request(method, params, type, request) }

    /** Run a request again once after the engine lost the session; a second loss before the next scan is an error. */
    private fun <T> recovering(reopen: () -> Unit, run: () -> T): T =
        try {
            run()
        } catch (error: RuntimeException) {
            val lost = error is EngineStopped || (error is EngineError && error.code == NO_SESSION)
            if (!lost || restarted) throw error
            restarted = true
            reopen()
            run()
        }

    private companion object {
        val NO_ROWS = Rows(0u, 0u, emptyList())
    }
}

/** Unpack a gzip export. An [EngineError] that starts with "Output is not empty" asks for [force]. */
fun restoreExport(engine: Engine, path: String, dest: String, force: Boolean): RestoreResult =
    engine.request("restore", RestoreParams(path, dest, force), RestoreResult::class.java)
