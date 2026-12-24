package com.buildaicontext

import com.buildaicontext.engine.Catalog
import com.buildaicontext.engine.EngineCanceled
import com.buildaicontext.engine.ExportOptions
import com.buildaicontext.engine.ExportResult
import com.buildaicontext.engine.HostState
import com.buildaicontext.engine.ScanOptions
import com.buildaicontext.engine.RestoreError
import com.buildaicontext.engine.exportCatalog
import com.buildaicontext.engine.forcedScanPaths
import com.buildaicontext.engine.restoreExport
import com.buildaicontext.engine.scan
import com.buildaicontext.engine.ArtifactResult
import com.buildaicontext.engine.MAX_OUTPUT_BYTES
import com.buildaicontext.engine.pathInside
import com.buildaicontext.engine.writeStandaloneFiletree
import com.buildaicontext.engine.writeStandaloneGraph
import com.intellij.ide.actions.RevealFileAction
import com.intellij.notification.NotificationAction
import com.intellij.notification.NotificationGroupManager
import com.intellij.notification.NotificationType
import com.intellij.openapi.application.ApplicationManager
import com.intellij.openapi.components.Service
import com.intellij.openapi.fileChooser.FileChooser
import com.intellij.openapi.fileChooser.FileChooserDescriptorFactory
import com.intellij.openapi.fileEditor.FileEditorManager
import com.intellij.openapi.progress.ProgressIndicator
import com.intellij.openapi.progress.ProgressManager
import com.intellij.openapi.progress.Task
import com.intellij.openapi.project.Project
import com.intellij.openapi.ui.Messages
import com.intellij.openapi.vfs.LocalFileSystem
import java.io.File
import java.nio.file.Path
import java.util.concurrent.CopyOnWriteArrayList

@Service(Service.Level.PROJECT)
class BaicController(private val project: Project) {
    val state = HostState()
    @Volatile var lastExport: ExportResult? = null
        private set
    @Volatile var exporting = false
        private set
    private val listeners = CopyOnWriteArrayList<() -> Unit>()
    @Volatile private var exportWhenReady = false
    @Volatile var scanning = false
    // An option changed during a scan: scan again with the newest settings when it ends.
    @Volatile private var rescanRequested = false
        private set

    fun addListener(listener: () -> Unit) {
        listeners.add(listener)
    }

    fun removeListener(listener: () -> Unit) {
        listeners.remove(listener)
    }

    fun notifyChanged() {
        ApplicationManager.getApplication().invokeLater {
            listeners.forEach { it() }
        }
    }

    /** A folder picked in the panel. It is not saved, so every launch starts on the open project. */
    @Volatile var chosenFolder: String? = null
        private set

    /** The folder the panel works on: search, export, filetree, code graph and their output. */
    fun workspacePath(): String? = chosenFolder ?: project.basePath

    fun chooseFolder() {
        val current = workspacePath()?.let { LocalFileSystem.getInstance().findFileByPath(it) }
        val picked = FileChooser.chooseFile(
            FileChooserDescriptorFactory.createSingleFolderDescriptor().apply {
                title = "Choose the Folder to Work On"
                description = "Search, exports, filetrees and code graphs use this folder"
            },
            project,
            current,
        ) ?: return
        useFolder(picked.path)
    }

    /** Work on another folder; null goes back to the open project. */
    fun useFolder(folder: String?) {
        if (exporting) {
            Messages.showWarningDialog(project, "Wait for the export to finish before you change the folder.", "Build AI Context")
            return
        }
        val next = folder.takeUnless { it == project.basePath }
        if (next == chosenFolder) return
        synchronized(this) {
            chosenFolder = next
            exportWhenReady = false
            lastExport = null
            state.changeFolder()
        }
        scanProject()
        notifyChanged()
    }

    /** Paths the newest scan forced in; a Paths change rescans only when it names a new one. */
    @Volatile
    var lastForced: List<String> = emptyList()
        private set

    fun pathsNeedRescan(): Boolean =
        BaicSettings.getInstance().state.forceIgnored && state.filters.paths.any { it !in lastForced }

    fun scanProject(thenExport: Boolean = false) {
        val root = workspacePath() ?: return
        synchronized(this) {
            if (thenExport) exportWhenReady = true
            if (scanning) {
                rescanRequested = true
                return
            }
            scanning = true
        }
        notifyChanged()
        val settings = BaicSettings.getInstance().state
        ProgressManager.getInstance().run(object : Task.Backgroundable(project, "Build AI Context: Catalog", true) {
            override fun run(indicator: ProgressIndicator) {
                indicator.isIndeterminate = true
                indicator.text = "Loading catalog…"
                var completed = false
                try {
                    val catalog = scan(
                        root,
                        ScanOptions(
                            includeSecretFiles = settings.includeSecretFiles,
                            forceIgnoredPaths = forcedScanPaths(
                                settings.forceIgnored,
                                settings.forceIgnoredPaths,
                                state.filters.paths.toList(),
                                root,
                            ).also { lastForced = it },
                            forceIncludeFormats = settings.forceIncludeFormats.split(',', ';', ' ').map { it.trim() }.filter { it.isNotEmpty() },
                            excludeFormats = settings.excludeFormats.split(',', ';', ' ').map { it.trim() }.filter { it.isNotEmpty() },
                            isCanceled = { indicator.isCanceled },
                        ),
                    )
                    if (indicator.isCanceled) return
                    synchronized(this@BaicController) {
                        // The folder can change during a scan; the rescan then queued has the right files.
                        if (root == workspacePath()) {
                            state.maxFileLines = if (settings.forceBundle) 0 else settings.maxFileLines
                            state.applyScan(catalog)
                            completed = true
                        }
                    }
                } catch (_: EngineCanceled) {
                    // Cancellation leaves the previous catalog available.
                } catch (err: Exception) {
                    ApplicationManager.getApplication().invokeLater {
                        Messages.showErrorDialog(project, err.message ?: err.toString(), "Catalog failed")
                    }
                } finally {
                    val rescan = synchronized(this@BaicController) {
                        scanning = false
                        val again = rescanRequested
                        rescanRequested = false
                        again
                    }
                    if (rescan) {
                        ApplicationManager.getApplication().invokeLater { scanProject() }
                        return
                    }
                    val shouldExport = synchronized(this@BaicController) {
                        val queued = completed && exportWhenReady
                        exportWhenReady = false
                        queued
                    }
                    notifyChanged()
                    if (shouldExport) {
                        ApplicationManager.getApplication().invokeLater { exportSelection() }
                    }
                }
            }
        })
    }

    fun exportSelection() {
        if (exporting) return
        val catalog: Catalog = state.catalog ?: run {
            scanProject(thenExport = true)
            return
        }
        val selection = state.exportSelection()
        if (selection.files.isEmpty()) {
            Messages.showWarningDialog(project, "No files selected.", "Build AI Context")
            return
        }
        val settings = BaicSettings.getInstance().state
        if (settings.transport == "text" && settings.forceIncludeFormats.isNotBlank()) {
            Messages.showWarningDialog(project, "Extra formats require gzip transport.", "Build AI Context")
            return
        }
        if (settings.transport != "text" && settings.redact) {
            Messages.showWarningDialog(project, "Redaction requires text transport.", "Build AI Context")
            return
        }
        state.maxFileLines = if (settings.forceBundle) 0 else settings.maxFileLines
        var includeSecretFiles = settings.includeSecretFiles
        if (includeSecretFiles && !confirmSecrets()) includeSecretFiles = false
        val output = settings.outputDir.trim().ifEmpty { null }
        val graph = settings.writeGraph.takeIf { it == "txt" || it == "json" }
        exporting = true
        notifyChanged()
        ProgressManager.getInstance().run(object : Task.Backgroundable(project, "Build AI Context: Export", true) {
            override fun onFinished() {
                exporting = false
                notifyChanged()
            }

            override fun run(indicator: ProgressIndicator) {
                indicator.isIndeterminate = true
                indicator.text = "Writing bundles…"
                try {
                    val result = exportCatalog(
                        catalog,
                        selection,
                        ExportOptions(
                            outputDir = output,
                            maxFileLines = if (settings.forceBundle) 0 else state.exportMaxFileLines(),
                            redact = settings.redact,
                            projectOverview = settings.projectOverview,
                            writeGraph = graph,
                            updateGitignore = settings.updateGitignore,
                            includeSecretFiles = includeSecretFiles,
                            transport = settings.transport.ifBlank { "tar-gz" },
                            binaryPolicy = settings.binaryPolicy.ifBlank { "include" },
                            forceBundle = settings.forceBundle,
                            noSplit = settings.singleFile,
                            task = settings.task.trim().ifEmpty { null },
                            isCanceled = { indicator.isCanceled },
                        ),
                    )
                    if (indicator.isCanceled) return
                    lastExport = result
                    notifyChanged()
                    notifyExport(result)
                } catch (_: EngineCanceled) {
                    return
                } catch (err: Exception) {
                    ApplicationManager.getApplication().invokeLater {
                        Messages.showErrorDialog(project, err.message ?: err.toString(), "Export failed")
                    }
                }
            }
        })
    }

    fun applyLargeFileSetting() {
        val settings = BaicSettings.getInstance().state
        state.setLargeFileLimit(settings.maxFileLines, settings.forceBundle)
        notifyChanged()
    }

    fun clearFilters() {
        state.clearFilters()
        notifyChanged()
    }

    fun openLastExport() {
        lastExport?.let { RevealFileAction.openFile(File(it.outputDir)) }
    }

    fun openLastPrompt() {
        lastExport?.let {
            val vf = LocalFileSystem.getInstance().refreshAndFindFileByPath(it.promptPath)
            if (vf != null) FileEditorManager.getInstance(project).openFile(vf, true)
        }
    }

    fun generateFiletree() {
        val catalog = state.catalog ?: run {
            scanProject()
            return
        }
        val settings = BaicSettings.getInstance().state
        notifyArtifact("Filetree written") { writeStandaloneFiletree(catalog, settings.updateGitignore, sizeLimit(settings)) }
    }

    fun generateGraph() {
        val catalog = state.catalog ?: run {
            scanProject()
            return
        }
        val settings = BaicSettings.getInstance().state
        val format = if (settings.writeGraph == "json") "json" else "txt"
        notifyArtifact("Code graph written") {
            writeStandaloneGraph(catalog, format, settings.updateGitignore, sizeLimit(settings))
        }
    }

    private fun sizeLimit(settings: BaicSettings.State): Int? = if (settings.singleFile) null else MAX_OUTPUT_BYTES

    private fun notifyArtifact(label: String, write: () -> ArtifactResult) {
        val result = try {
            write()
        } catch (err: Exception) {
            Messages.showErrorDialog(project, err.message ?: err.toString(), "Build AI Context")
            return
        }
        val parts = if (result.paths.size > 1) " in ${result.paths.size} parts, with a prompt that explains them" else ""
        notifyPath((listOf("$label$parts") + result.oversized).joinToString(". "), result.paths.first())
    }

    fun restoreFromDisk() {
        val source = FileChooser.chooseFile(
            FileChooserDescriptorFactory.createSingleFolderDescriptor().apply {
                title = "Select a gzip export folder"
                description = "Folder with the manifest and payload"
            },
            project,
            null,
        ) ?: return
        val dest = FileChooser.chooseFile(
            FileChooserDescriptorFactory.createSingleFolderDescriptor().apply {
                title = "Select restore destination"
                description = "Empty folder to unpack sources into"
            },
            project,
            null,
        ) ?: return
        try {
            val (path, count) = try {
                restoreExport(Path.of(source.path), Path.of(dest.path), false)
            } catch (err: RestoreError) {
                if (err.message?.startsWith("Output is not empty") != true) throw err
                val choice = Messages.showYesNoDialog(
                    project,
                    "${dest.path} is not empty. Replace its contents with the restored files? (CLI --restore-force)",
                    "Restore Into Non-Empty Folder",
                    "Replace",
                    "Cancel",
                    Messages.getWarningIcon(),
                )
                if (choice != Messages.YES) return
                restoreExport(Path.of(source.path), Path.of(dest.path), true)
            }
            notifyPath("Restored $count file(s)", path.toString())
        } catch (err: RestoreError) {
            Messages.showErrorDialog(project, err.message, "Restore failed")
        } catch (err: Exception) {
            Messages.showErrorDialog(project, err.message ?: err.toString(), "Restore failed")
        }
    }

    fun addPath(absPath: String) {
        val root = workspacePath() ?: return
        val rel = pathInside(root, absPath) ?: run {
            Messages.showWarningDialog(project, "$absPath is outside the working folder $root.", "Build AI Context")
            return
        }
        state.addPath(rel)
        if (state.catalog == null) scanProject()
        notifyChanged()
    }

    private fun confirmSecrets(): Boolean {
        return Messages.showYesNoDialog(
            project,
            "Include secret-like files (.env, keys, certificates) in this export? This may leak secrets into export bundles.",
            "Build AI Context",
            Messages.getWarningIcon(),
        ) == Messages.YES
    }

    private fun notifyPath(title: String, path: String) {
        ApplicationManager.getApplication().invokeLater {
            val group = NotificationGroupManager.getInstance().getNotificationGroup("Build AI Context")
            val notification = group.createNotification(title, path, NotificationType.INFORMATION)
            notification.addAction(
                NotificationAction.createSimple("Reveal") {
                    RevealFileAction.openFile(File(path))
                },
            )
            notification.notify(project)
        }
    }

    private fun notifyExport(result: ExportResult) {
        ApplicationManager.getApplication().invokeLater {
            val group = NotificationGroupManager.getInstance().getNotificationGroup("Build AI Context")
            val notification = group.createNotification(
                "Export complete",
                result.outputDir,
                NotificationType.INFORMATION,
            )
            notification.addAction(
                NotificationAction.createSimple("Reveal") {
                    RevealFileAction.openFile(File(result.outputDir))
                },
            )
            notification.addAction(
                NotificationAction.createSimple("Open Agent Contract") {
                    val vf = LocalFileSystem.getInstance().refreshAndFindFileByPath(result.promptPath)
                    if (vf != null) FileEditorManager.getInstance(project).openFile(vf, true)
                },
            )
            notification.notify(project)
        }
    }
}
