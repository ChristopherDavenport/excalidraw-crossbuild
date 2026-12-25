package excalidraw.crossbuild.sample

import android.app.Activity
import android.graphics.Color
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.widget.Button
import android.widget.FrameLayout
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.TextView
import excalidraw.crossbuild.ExcalidrawEditorView
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import uniffi.excalidraw_crossbuild_ffi.Tool
import java.io.File

/**
 * Opens a scene in the library's [ExcalidrawEditorView], with a toolbar of
 * tools (with the view's text tool), undo, redo, delete and save. Text is
 * edited in the view.
 */
class MainActivity : Activity() {
    private lateinit var doc: ExcalidrawDocument
    private lateinit var editor: ExcalidrawEditorView
    private lateinit var status: TextView
    private val savedFile by lazy { File(filesDir, "sample.excalidraw") }
    private val toolButtons = LinkedHashMap<Tool, Button>()
    private lateinit var textButton: Button

    private val tools = listOf(
        Tool.SELECTION to "Select",
        Tool.LASSO to "Lasso",
        Tool.RECTANGLE to "Rect",
        Tool.ELLIPSE to "Ellipse",
        Tool.ARROW to "Arrow",
        Tool.LINE to "Line",
        Tool.FREEDRAW to "Draw",
    )

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val fresh = intent.getBooleanExtra("fresh", false)
        val bytes = if (savedFile.exists() && !fresh) savedFile.readBytes() else assets.open("sample.excalidraw").use { it.readBytes() }
        doc = ExcalidrawDocument.open(bytes)

        status = TextView(this).apply { setPadding(24, 16, 24, 16); setTextColor(Color.DKGRAY) }
        editor = ExcalidrawEditorView(this).apply {
            doc = this@MainActivity.doc
            onToolChange = { showTool(it) }
            onChange = { status.text = "${this@MainActivity.doc.elementIds().size} elements (unsaved)" }
            onTextToolChange = { showTool(tool) }
            onError = { status.text = "Error: ${it.message}" }
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            for ((tool, label) in tools) {
                val b = button(label) { editor.tool = tool }
                toolButtons[tool] = b
                addView(b)
            }
            textButton = button("Text") { editor.textTool = true }
            addView(textButton)
            addView(button("Undo") { editor.undo() })
            addView(button("Redo") { editor.redo() })
            addView(button("Delete") { editor.deleteSelection() })
            addView(button("Save") { save() })
            addView(status)
        }
        setContentView(
            FrameLayout(this).apply {
                addView(editor)
                addView(
                    HorizontalScrollView(this@MainActivity).apply {
                        setBackgroundColor(0xFFF1F3F5.toInt())
                        addView(bar)
                    },
                    FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM),
                )
            },
        )
        editor.post { editor.zoomToFit() }
        showTool(editor.tool)
        status.text = "${doc.elementIds().size} elements"
    }

    private fun button(label: String, onClick: () -> Unit) = Button(this).apply {
        text = label
        isAllCaps = false
        setOnClickListener { onClick() }
    }

    private fun showTool(tool: Tool) {
        val text = editor.textTool
        for ((t, b) in toolButtons) b.alpha = if (t == tool && !text) 1f else 0.5f
        textButton.alpha = if (text) 1f else 0.5f
    }

    private fun save() {
        savedFile.writeText(doc.toJson(false))
        status.text = "Saved ${savedFile.length()} bytes to ${savedFile.path}"
        Log.i("ExcalidrawSample", status.text.toString())
    }
}
