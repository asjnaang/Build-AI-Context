package com.buildaicontext

import com.buildaicontext.engine.unmatchedPathsNote
import com.buildaicontext.engine.loadPolicy
import com.intellij.openapi.Disposable
import com.intellij.openapi.project.Project
import com.intellij.ui.CheckboxTree
import com.intellij.ui.CheckedTreeNode
import com.intellij.ui.SimpleTextAttributes
import com.intellij.util.ui.ThreeStateCheckBox
import com.intellij.ui.components.ActionLink
import com.intellij.ui.components.JBScrollPane
import com.intellij.ui.components.JBTextField
import com.intellij.ui.dsl.builder.AlignX
import com.intellij.ui.dsl.builder.panel
import com.intellij.util.ui.JBUI
import com.intellij.util.ui.UIUtil
import java.awt.Color
import java.awt.Component
import java.awt.Cursor
import java.awt.Dimension
import java.awt.FlowLayout
import java.awt.Font
import java.awt.Graphics
import java.awt.Graphics2D
import java.awt.GridBagConstraints
import java.awt.GridBagLayout
import java.awt.GridLayout
import java.awt.Insets
import java.awt.RenderingHints
import javax.swing.Box
import javax.swing.BoxLayout
import javax.swing.JButton
import javax.swing.JCheckBox
import javax.swing.JComboBox
import javax.swing.JComponent
import javax.swing.JLabel
import javax.swing.JPanel
import javax.swing.JTree
import javax.swing.SwingConstants
import javax.swing.event.DocumentEvent
import javax.swing.event.DocumentListener
import javax.swing.plaf.basic.BasicButtonUI
import javax.swing.tree.DefaultTreeModel
import javax.swing.tree.TreePath

class BaicPanel(private val project: Project) : com.intellij.openapi.ui.SimpleToolWindowPanel(true, true), Disposable {
    private val controller = project.getService(BaicController::class.java)
    private val categoryBoxes = LinkedHashMap<String, JCheckBox>()
    private val keywordField = JBTextField()
    private val searchField = JBTextField()
    private lateinit var formatBox: JComboBox<String>
    private val nameField = JBTextField()
    private val pathField = JBTextField()
    private val treeRoot = CheckedTreeNode("files")
    private val treeModel = DefaultTreeModel(treeRoot)
    private val tree: CheckboxTree
    private lateinit var summaryLabel: JLabel
    private lateinit var oversizedLabel: JLabel
    private lateinit var pathsNoteLabel: JLabel
    private lateinit var resultPanel: JPanel
    private lateinit var outputLabel: JLabel
    private lateinit var folderLabel: JLabel
    private lateinit var projectLink: ActionLink
    private lateinit var exportButton: JButton
    private lateinit var selectAllBox: ThreeStateCheckBox
    private lateinit var clearFiltersLink: ActionLink
    private var appliedSearch = "" to ""
    private var rebuilding = false

    private val reloadListener: () -> Unit = { reload() }

    override fun dispose() {
        controller.removeListener(reloadListener)
    }

    init {
        tree = object : CheckboxTree(FileRenderer(), treeRoot) {
            override fun onNodeStateChanged(node: CheckedTreeNode) {
                if (rebuilding) return
                fun syncChecked(current: CheckedTreeNode) {
                    val row = current.userObject as? FileRow
                    if (row != null) {
                        if (current.isChecked) controller.state.checked.add(row.relPath)
                        else controller.state.checked.remove(row.relPath)
                    }
                    for (index in 0 until current.childCount) {
                        syncChecked(current.getChildAt(index) as CheckedTreeNode)
                    }
                }
                syncChecked(node)
                updateSummary()
            }
        }
        tree.model = treeModel
        tree.isRootVisible = false
        tree.accessibleContext.accessibleName = "Files for export"

        setContent(buildUi())
        controller.addListener(reloadListener)
        reload()
        controller.scanProject()
    }

    private fun buildUi(): JComponent {
        val policy = loadPolicy()
        val categoriesPanel = JPanel().apply {
            layout = GridLayout(0, 1, 4, 2)
            border = JBUI.Borders.empty(4)
        }
        for (category in policy.categoryDescriptions.keys) {
            val box = JCheckBox(category)
            box.addActionListener {
                if (rebuilding) return@addActionListener
                val selected = categoryBoxes.filter { it.value.isSelected }.keys.toList()
                controller.state.filters.categoriesConstrained = true
                controller.state.filters.categories.clear()
                controller.state.filters.categories.addAll(selected)
                controller.state.catalog?.let { controller.state.applyScan(it) }
                reload()
            }
            categoryBoxes[category] = box
            categoriesPanel.add(box)
        }

        keywordField.emptyText.text = "Keywords"
        nameField.emptyText.text = "Filename substring"
        pathField.emptyText.text = "Paths"
        listen(keywordField) { controller.state.setKeywords(keywordField.text.orEmpty()) }
        listen(nameField) { controller.state.setNameFilters(nameField.text.orEmpty()) }
        // Paths feed the ignored-folder scan: rescan on Enter, on focus loss, and shortly after typing or a paste stops.
        val rescanForPaths = {
            val settings = BaicSettings.getInstance().state
            if (!rebuilding && controller.pathsNeedRescan()) controller.scanProject()
        }
        val pathsRescanTimer = javax.swing.Timer(700) { rescanForPaths() }.apply { isRepeats = false }
        listen(pathField) {
            controller.state.setPaths(pathField.text.orEmpty(), controller.workspacePath())
            pathsRescanTimer.restart()
        }
        pathField.addActionListener {
            pathsRescanTimer.stop()
            rescanForPaths()
        }
        pathField.addFocusListener(object : java.awt.event.FocusAdapter() {
            override fun focusLost(event: java.awt.event.FocusEvent?) {
                if (!pathsRescanTimer.isRunning) return
                pathsRescanTimer.stop()
                rescanForPaths()
            }
        })
        searchField.emptyText.text = "Search files…"
        searchField.accessibleContext.accessibleName = "Search files"
        listen(searchField) { controller.state.searchQuery = searchField.text.orEmpty() }
        formatBox = JComboBox(arrayOf("All formats"))
        formatBox.prototypeDisplayValue = "All formats"
        formatBox.addActionListener {
            if (rebuilding) return@addActionListener
            controller.state.formatFilter = (formatBox.selectedItem as? String).orEmpty().takeUnless { it == "All formats" }.orEmpty()
            reload()
        }

        exportButton = primaryButton("Export") { controller.exportSelection() }
        selectAllBox = ThreeStateCheckBox("Select all results").apply {
            setThirdStateEnabled(false)
            addActionListener {
                if (rebuilding) return@addActionListener
                controller.state.setResultsChecked(state == ThreeStateCheckBox.State.SELECTED)
                reload()
            }
        }
        clearFiltersLink = ActionLink("Clear filters") {
            controller.state.searchQuery = ""
            controller.state.formatFilter = ""
            reload()
            searchField.requestFocusInWindow()
        }

        val settings = BaicSettings.getInstance().state
        val transportBox = JComboBox(arrayOf("gzip", "text")).apply {
            selectedItem = if (settings.transport == "text") "text" else "gzip"
            addActionListener {
                BaicSettings.getInstance().state.transport = if (selectedItem == "text") "text" else "tar-gz"
                updateSummary()
            }
        }
        val forceBundleBox = JCheckBox("Include large files").apply {
            isSelected = settings.forceBundle
            addActionListener {
                BaicSettings.getInstance().state.forceBundle = isSelected
                controller.applyLargeFileSetting()
            }
        }
        val forceIgnoredBox = JCheckBox("Include ignored paths").apply {
            isSelected = settings.forceIgnored
            addActionListener {
                BaicSettings.getInstance().state.forceIgnored = isSelected
                controller.scanProject()
            }
        }
        val ignoredPathsField = JBTextField(settings.forceIgnoredPaths).apply {
            emptyText.text = "outputs/cache/, generated/"
            addActionListener {
                if (BaicSettings.getInstance().state.forceIgnored) controller.scanProject()
            }
            addFocusListener(object : java.awt.event.FocusAdapter() {
                override fun focusLost(event: java.awt.event.FocusEvent?) {
                    if (!rebuilding && BaicSettings.getInstance().state.forceIgnored) controller.scanProject()
                }
            })
        }
        val ignoredRescanTimer = javax.swing.Timer(700) {
            if (!rebuilding && BaicSettings.getInstance().state.forceIgnored) controller.scanProject()
        }.apply { isRepeats = false }
        listen(ignoredPathsField) {
            BaicSettings.getInstance().state.forceIgnoredPaths = ignoredPathsField.text.orEmpty()
            ignoredRescanTimer.restart()
        }
        val singleFileBox = JCheckBox("Single file (no split)").apply {
            isSelected = settings.singleFile
            addActionListener { BaicSettings.getInstance().state.singleFile = isSelected }
        }
        val excludeField = JBTextField(settings.excludePaths).apply {
            emptyText.text = "history/,docs/,tests/"
        }
        listen(excludeField) {
            BaicSettings.getInstance().state.excludePaths = excludeField.text.orEmpty()
            controller.state.filters.excludePaths.clear()
            controller.state.filters.excludePaths.addAll(excludeField.text.orEmpty().split(',', ';').map { it.trim() }.filter { it.isNotEmpty() })
            updateSummary()
        }
        excludeField.addActionListener { reload() }
        excludeField.addFocusListener(object : java.awt.event.FocusAdapter() {
            override fun focusLost(event: java.awt.event.FocusEvent?) { if (!rebuilding) reload() }
        })
        controller.state.filters.excludePaths.clear()
        controller.state.filters.excludePaths.addAll(settings.excludePaths.split(',', ';').map { it.trim() }.filter { it.isNotEmpty() })
        val excludeFormatsField = JBTextField(settings.excludeFormats).apply {
            emptyText.text = ".md, .pdf"
        }
        listen(excludeFormatsField) {
            BaicSettings.getInstance().state.excludeFormats = excludeFormatsField.text.orEmpty()
        }
        excludeFormatsField.addActionListener { controller.scanProject() }
        excludeFormatsField.addFocusListener(object : java.awt.event.FocusAdapter() {
            override fun focusLost(event: java.awt.event.FocusEvent?) { if (!rebuilding) controller.scanProject() }
        })
        val formatsField = JBTextField(settings.forceIncludeFormats).apply {
            emptyText.text = ".sqlite3"
        }
        listen(formatsField) {
            BaicSettings.getInstance().state.forceIncludeFormats = formatsField.text.orEmpty()
        }
        val taskField = JBTextField(settings.task).apply {
            emptyText.text = "Task for baic_prompt.md"
        }
        listen(taskField) { BaicSettings.getInstance().state.task = taskField.text.orEmpty() }
        val advanced = panel {
            row { cell(forceBundleBox) }
            row { cell(forceIgnoredBox) }
            row("Ignored paths to add") { cell(ignoredPathsField).align(AlignX.FILL) }
            row { cell(singleFileBox) }
            row("Exclude paths") { cell(excludeField).align(AlignX.FILL) }
            row("Exclude formats") { cell(excludeFormatsField).align(AlignX.FILL) }
            row("Extra formats") { cell(formatsField).align(AlignX.FILL) }
        }.apply { isVisible = false }
        val advancedButton = disclosure("Advanced options", open = false) { open ->
            advanced.isVisible = open
            advanced.parent.revalidate()
            advanced.parent.repaint()
        }
        val filters = column().apply {
            add(panel {
                row("Package") { cell(transportBox) }
                row("Task") { cell(taskField).align(AlignX.FILL) }
                row("Categories") { cell(categoriesPanel).align(AlignX.FILL) }
                row("Keywords") { cell(keywordField).align(AlignX.FILL) }
                row("Filename") { cell(nameField).align(AlignX.FILL) }
                row("Paths") { cell(pathField).align(AlignX.FILL) }
            })
            add(hug(advancedButton))
            add(advanced)
            isVisible = false
        }
        val filtersButton = disclosure("Export options", open = false) { open ->
            filters.isVisible = open
            revalidate()
        }

        summaryLabel = JLabel("Cataloging this project…")
        oversizedLabel = JLabel().apply {
            foreground = UIUtil.getContextHelpForeground()
            isVisible = false
        }
        pathsNoteLabel = JLabel().apply {
            foreground = com.intellij.ui.JBColor.namedColor("Label.errorForeground", com.intellij.ui.JBColor.RED)
            isVisible = false
            accessibleContext.accessibleName = "Paths note"
        }

        folderLabel = JLabel().apply { minimumSize = Dimension(0, preferredSize.height) }
        val chooseButton = JButton("…").apply {
            toolTipText = "Choose another folder"
            accessibleContext.accessibleName = "Choose another folder"
            margin = JBUI.insets(0, 6)
            addActionListener { controller.chooseFolder() }
        }
        val folderRow = JPanel(java.awt.BorderLayout(6, 0)).apply {
            isOpaque = false
            add(folderLabel, java.awt.BorderLayout.CENTER)
            add(chooseButton, java.awt.BorderLayout.EAST)
        }
        projectLink = ActionLink("Back to current project") { controller.useFolder(null) }

        val header = column().apply {
            border = JBUI.Borders.empty(10, 12, 4, 12)
            add(hug(folderRow))
            add(hug(projectLink))
            add(Box.createVerticalStrut(6))
            add(hug(searchField))
            add(Box.createVerticalStrut(6))
            add(hug(optionRow("File format", formatBox)))
            add(Box.createVerticalStrut(6))
            add(hug(summaryLabel))
            add(hug(oversizedLabel))
            add(hug(pathsNoteLabel))
            add(Box.createVerticalStrut(8))
            add(hug(exportButton))
            add(Box.createVerticalStrut(6))
            add(hug(selectAllBox))
            add(hug(clearFiltersLink))
        }

        val filesScroll = JBScrollPane(tree).apply {
            alignmentX = Component.LEFT_ALIGNMENT
            minimumSize = Dimension(0, 220)
            preferredSize = Dimension(0, 220)
            maximumSize = Dimension(Int.MAX_VALUE, 220)
        }
        val filesToggle = disclosure("Files", open = true) { open ->
            filesScroll.isVisible = open
            revalidate()
        }

        resultPanel = JPanel(FlowLayout(FlowLayout.LEFT, 8, 0)).apply {
            isOpaque = false
            add(ActionLink("Open prompt") { controller.openLastPrompt() })
            add(ActionLink("Reveal output") { controller.openLastExport() })
        }
        outputLabel = JLabel("Output").apply { foreground = UIUtil.getContextHelpForeground() }
        val south = column().apply {
            border = JBUI.Borders.empty(6, 12, 10, 12)
            add(hug(JPanel(FlowLayout(FlowLayout.LEFT, 8, 0)).apply {
                isOpaque = false
                add(ActionLink("Refresh") { controller.scanProject() })
                add(ActionLink("Restore gzip") { controller.restoreFromDisk() })
            }))
            add(hug(filtersButton))
            add(filters)
            add(hug(resultPanel))
            add(hug(outputLabel))
            add(hug(JLabel("Build AI Context v${pluginVersion()}").apply {
                foreground = UIUtil.getContextHelpForeground()
                font = JBUI.Fonts.smallFont()
                border = JBUI.Borders.emptyTop(8)
            }))
        }

        val wrapper = column().apply {
            border = JBUI.Borders.empty()
            add(header)
            add(hug(filesToggle))
            add(filesScroll)
            add(south)
        }
        return JBScrollPane(wrapper).apply {
            border = JBUI.Borders.empty()
            horizontalScrollBarPolicy = javax.swing.ScrollPaneConstants.HORIZONTAL_SCROLLBAR_NEVER
        }
    }

    private fun column(): JPanel = JPanel().apply {
        layout = BoxLayout(this, BoxLayout.Y_AXIS)
        alignmentX = Component.LEFT_ALIGNMENT
    }

    private fun hug(component: JComponent): JComponent {
        component.alignmentX = Component.LEFT_ALIGNMENT
        val height = component.preferredSize.height.coerceAtLeast(component.minimumSize.height).coerceAtLeast(22)
        component.maximumSize = Dimension(Int.MAX_VALUE, height)
        return component
    }

    private fun optionRow(label: String, field: JComponent): JPanel =
        JPanel(GridBagLayout()).apply {
            isOpaque = false
            val caption = JLabel(label).apply { labelFor = field }
            val constraints = GridBagConstraints()
            constraints.anchor = GridBagConstraints.WEST
            constraints.weightx = 0.0
            add(caption, constraints)
            constraints.gridx = 1
            constraints.anchor = GridBagConstraints.EAST
            constraints.weightx = 1.0
            constraints.fill = GridBagConstraints.HORIZONTAL
            constraints.insets = Insets(0, 12, 0, 0)
            field.minimumSize = Dimension(96, field.preferredSize.height)
            add(field, constraints)
        }

    private fun disclosure(title: String, open: Boolean, onToggle: (Boolean) -> Unit): JButton {
        var shown = open
        return JButton(if (shown) "▾ $title" else "▸ $title").apply {
            isContentAreaFilled = false
            isBorderPainted = false
            isFocusPainted = true
            horizontalAlignment = SwingConstants.LEFT
            alignmentX = Component.LEFT_ALIGNMENT
            cursor = Cursor.getPredefinedCursor(Cursor.HAND_CURSOR)
            addActionListener {
                shown = !shown
                text = if (shown) "▾ $title" else "▸ $title"
                onToggle(shown)
            }
        }
    }

    private fun primaryButton(text: String, onClick: () -> Unit): JButton {
        val fill = Color(0x35, 0x74, 0xF0)
        val muted = Color(0x8A, 0xAE, 0xF2)
        return JButton(text).apply {
            isOpaque = false
            isContentAreaFilled = false
            isBorderPainted = false
            font = font.deriveFont(Font.BOLD)
            cursor = Cursor.getPredefinedCursor(Cursor.HAND_CURSOR)
            accessibleContext.accessibleName = text
            addActionListener { onClick() }
            setUI(object : BasicButtonUI() {
                override fun getPreferredSize(c: JComponent): Dimension {
                    val size = super.getPreferredSize(c)
                    return Dimension(size.width.coerceAtLeast(120), size.height.coerceAtLeast(32))
                }

                override fun paint(g: Graphics, c: JComponent) {
                    val button = c as JButton
                    val canvas = g.create() as Graphics2D
                    try {
                        canvas.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON)
                        canvas.color = if (button.isEnabled) fill else muted
                        canvas.fillRoundRect(0, 0, c.width, c.height, 8, 8)
                        canvas.color = Color.WHITE
                        canvas.font = button.font
                        val metrics = canvas.fontMetrics
                        val label = button.text.orEmpty()
                        val x = (c.width - metrics.stringWidth(label)) / 2
                        val y = (c.height - metrics.height) / 2 + metrics.ascent
                        canvas.drawString(label, x, y)
                    } finally {
                        canvas.dispose()
                    }
                }
            })
        }
    }

    /** The field whose change is being handled. */
    private var editing: JBTextField? = null

    private fun listen(field: JBTextField, apply: () -> Unit) {
        field.document.addDocumentListener(object : DocumentListener {
            override fun insertUpdate(e: DocumentEvent) = onChange()
            override fun removeUpdate(e: DocumentEvent) = onChange()
            override fun changedUpdate(e: DocumentEvent) = onChange()
            private fun onChange() {
                if (rebuilding) return
                editing = field
                try {
                    apply()
                    reload()
                } finally {
                    editing = null
                }
            }
        })
    }

    fun reload() {
        rebuilding = true
        try {
            val catalog = controller.state.catalog
            if (catalog != null) {
                val formats = listOf("All formats") + controller.state.availableFormats()
                if ((0 until formatBox.itemCount).map { formatBox.getItemAt(it) } != formats) {
                    formatBox.removeAllItems()
                    formats.forEach { formatBox.addItem(it) }
                }
                formatBox.selectedItem = controller.state.formatFilter.ifEmpty { "All formats" }
                val counts = catalog.files.groupingBy { it.category }.eachCount()
                for ((category, box) in categoryBoxes) {
                    val n = counts[category] ?: 0
                    box.text = "${category.replace('_', ' ')} ($n)"
                    box.isVisible = n > 0
                    box.isSelected = if (!controller.state.filters.categoriesConstrained) {
                        n > 0
                    } else {
                        controller.state.categoryChecked(category)
                    }
                }
            }
            syncField(keywordField, controller.state.filters.keywords.joinToString(" "))
            syncField(searchField, controller.state.searchQuery)
            syncField(nameField, controller.state.filters.nameFilters.joinToString(" "))
            syncField(pathField, controller.state.filters.paths.joinToString(", "))
            val (included, oversized) = controller.state.visibleFiles()
            val oversizedSet = oversized.map { it.relPath }.toSet()
            val all = included + oversized
            val search = controller.state.searchQuery to controller.state.formatFilter
            val filterChanged = search != appliedSearch
            val filtering = search.first.isNotEmpty() || search.second.isNotEmpty()
            appliedSearch = search
            clearFiltersLink.isVisible = filtering
            val selectedFile = (tree.lastSelectedPathComponent as? CheckedTreeNode)?.userObject as? FileRow
            val scrollPane = tree.parent?.parent as? JBScrollPane
            val scrollPosition = scrollPane?.viewport?.viewPosition
            val expanded = tree.getExpandedDescendants(TreePath(treeRoot.path))
                ?.toList().orEmpty()
                .map { path -> path.path.drop(1).joinToString("/") { it.toString() } }
            val newRoot = CheckedTreeNode("files")
            var selectedNode: CheckedTreeNode? = null
            val dirNodes = HashMap<String, CheckedTreeNode>()
            dirNodes[""] = newRoot
            fun dirNode(dir: String): CheckedTreeNode {
                dirNodes[dir]?.let { return it }
                val parent = if (dir.contains('/')) dir.substringBeforeLast('/') else ""
                val name = dir.substringAfterLast('/')
                val node = CheckedTreeNode(name)
                dirNode(parent).add(node)
                dirNodes[dir] = node
                return node
            }
            for (file in all.sortedBy { it.relPath }) {
                val dir = if (file.relPath.contains('/')) file.relPath.substringBeforeLast('/') else ""
                val name = file.relPath.substringAfterLast('/')
                val node = CheckedTreeNode(
                    FileRow(
                        relPath = file.relPath,
                        oversized = file.relPath in oversizedSet,
                        category = file.category,
                        name = name,
                        lineCount = file.lineCount,
                    ),
                )
                node.isChecked = file.relPath in controller.state.checked
                if (file.relPath == selectedFile?.relPath) selectedNode = node
                dirNode(dir).add(node)
            }
            treeRoot.removeAllChildren()
            while (newRoot.childCount > 0) {
                treeRoot.add(newRoot.getChildAt(0) as CheckedTreeNode)
            }
            treeModel.reload()
            val directoriesToExpand = when {
                filterChanged && filtering -> dirNodes.keys
                filterChanged || expanded.isEmpty() -> dirNodes.keys.filter { '/' !in it }
                else -> expanded
            }
            for (dir in directoriesToExpand) {
                if (dir.isEmpty()) continue
                val node = dirNodes[dir] ?: continue
                tree.expandPath(TreePath(node.path))
            }
            if (!filterChanged) {
                selectedNode?.let { tree.selectionPath = TreePath(it.path) }
                scrollPosition?.let { scrollPane.viewport.viewPosition = it }
            }
            updateSummary()
        } finally {
            rebuilding = false
        }
    }

    private fun syncField(field: JBTextField, value: String) {
        // A field cannot be changed while it reports a change. The next reload shows the tidied text.
        if (field !== editing && field.text != value) field.text = value
    }

    private fun updateFolder() {
        val root = controller.workspacePath()
        val chosen = controller.chosenFolder != null
        // A chosen folder shows its whole path, so it is clear where output goes.
        folderLabel.text = if (chosen) root else root?.let { java.nio.file.Path.of(it).fileName?.toString() ?: it } ?: "No folder"
        folderLabel.toolTipText = root
        projectLink.isVisible = chosen && project.basePath != null
        outputLabel.text = controller.lastExport?.let { "Output: ${it.outputDir}" }.orEmpty()
        outputLabel.toolTipText = controller.lastExport?.outputDir
        outputLabel.isVisible = controller.lastExport != null
    }

    private fun updateSummary() {
        updateFolder()
        val catalog = controller.state.catalog
        resultPanel.isVisible = controller.lastExport != null
        if (catalog == null) {
            val loading = controller.scanning
            summaryLabel.text = if (loading) "Cataloging this folder…" else "Catalog unavailable"
            oversizedLabel.isVisible = false
            pathsNoteLabel.isVisible = false
            hug(summaryLabel)
            tree.emptyText.text = if (loading) "Files will appear here when cataloging finishes." else "Refresh the catalog to try again."
            exportButton.text = if (controller.exporting) "Exporting…" else if (loading) "Export when ready" else "Export"
            exportButton.isEnabled = loading && !controller.exporting
            selectAllBox.state = ThreeStateCheckBox.State.NOT_SELECTED
            selectAllBox.isEnabled = false
            return
        }
        val (included, oversized) = controller.state.visibleFiles()
        val visible = (included + oversized).mapTo(HashSet()) { it.relPath }
        val selected = controller.state.checked.count { it in visible }
        val transport = if (BaicSettings.getInstance().state.transport == "text") "text" else "gzip"
        summaryLabel.text = "${visible.size} results · $selected selected · $transport"
        oversizedLabel.text = "${oversized.size} large files start unchecked"
        oversizedLabel.isVisible = oversized.isNotEmpty()
        val pathsNote = unmatchedPathsNote(controller.state.unmatchedPaths(), BaicSettings.getInstance().state.forceIgnored)
        pathsNoteLabel.text = "<html>${com.intellij.openapi.util.text.StringUtil.escapeXmlEntities(pathsNote)}</html>"
        pathsNoteLabel.isVisible = pathsNote.isNotEmpty()
        hug(summaryLabel)
        hug(oversizedLabel)
        hug(pathsNoteLabel)
        tree.emptyText.text = if (clearFiltersLink.isVisible) {
            "No files match your search and format."
        } else {
            "No supported files match the current options."
        }
        exportButton.text = when {
            controller.exporting -> "Exporting…"
            selected == 1 -> "Export 1 file"
            else -> "Export $selected files"
        }
        exportButton.isEnabled = selected > 0 && !controller.exporting
        val checked = visible.count { it in controller.state.checked }
        selectAllBox.isEnabled = visible.isNotEmpty()
        selectAllBox.state = when {
            checked == 0 -> ThreeStateCheckBox.State.NOT_SELECTED
            checked == visible.size -> ThreeStateCheckBox.State.SELECTED
            else -> ThreeStateCheckBox.State.DONT_CARE
        }
    }

    private data class FileRow(
        val relPath: String,
        val oversized: Boolean,
        val category: String,
        val name: String,
        val lineCount: Int,
    ) {
        override fun toString(): String = name
    }

    private class FileRenderer : CheckboxTree.CheckboxTreeCellRenderer() {
        override fun customizeRenderer(
            tree: JTree,
            value: Any?,
            selected: Boolean,
            expanded: Boolean,
            leaf: Boolean,
            row: Int,
            hasFocus: Boolean,
        ) {
            val node = value as? CheckedTreeNode ?: return
            val user = node.userObject
            if (user is FileRow) {
                textRenderer.append(user.name)
                if (user.oversized) {
                    textRenderer.append(" large", SimpleTextAttributes.GRAYED_ATTRIBUTES)
                }
            } else {
                textRenderer.append(user?.toString() ?: "")
            }
        }
    }
}

/** The installed plugin version, shown in the panel so a stale or duplicate install is visible. */
internal fun pluginVersion(): String =
    com.intellij.ide.plugins.PluginManagerCore.getPlugin(com.intellij.openapi.extensions.PluginId.getId("com.asjnaang.buildaicontext"))?.version ?: "unknown"
