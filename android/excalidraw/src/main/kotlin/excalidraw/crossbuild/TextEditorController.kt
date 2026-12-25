package excalidraw.crossbuild

import android.content.Context
import android.graphics.Color
import android.graphics.Paint
import android.os.Build
import android.text.InputType
import android.util.TypedValue
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import org.json.JSONObject
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import uniffi.excalidraw_crossbuild_ffi.UndoCapture
import kotlin.math.ceil
import kotlin.math.roundToInt

/**
 * The text editor of [ExcalidrawEditorView]: an [EditText] over the canvas
 * where a text element (or a shape's label) is typed. The port of the web
 * editor's `TextEditorController`
 * (web/packages/excalidraw-crossbuild-lit/src/text-editor.ts), itself after
 * upstream's `textWysiwyg` (packages/excalidraw/wysiwyg/textWysiwyg.tsx)
 * and App.tsx's `startTextEditing`. What a double tap edits is decided by
 * the core (`doubleTap`, upstream's `handleCanvasDoubleClick`).
 *
 * DEVIATION: upstream updates the element on every input. Here the text is
 * applied once, at commit, because the document's `setText` commits an
 * undo step per call; while typing, only the edit box grows.
 *
 * It ends ([commit]) on a press on the canvas, the back key (which also
 * hides the keyboard), Escape or Ctrl+Enter on a hardware keyboard, and
 * when the edit box loses the focus.
 */
class TextEditorController internal constructor(private val host: Host) {
    /** What the text editor needs from its [ExcalidrawEditorView]. */
    internal interface Host {
        val doc: ExcalidrawDocument?
        val context: Context
        /** Where the edit box goes. */
        val frame: FrameLayout
        val zoom: Double
        /** dp to pixels. */
        val density: Float
        /** A scene point in the view, in dp. */
        fun sceneToView(x: Double, y: Double): Pair<Double, Double>
        /** The bundled fonts. */
        val fonts: ExcalidrawFonts
        /** Elements the view should not paint. */
        fun setHidden(ids: Set<String>)
        fun <T> guard(run: () -> T): T?
        /** Calls the view's `onChange`. */
        fun changed()
        fun refresh()
        /** Gives the view the keyboard focus (upstream's `focusContainer`). */
        fun focusEditor()
    }

    /** The style of the text (existing element, or current item for new text). */
    private class Style(
        val x: Double,
        val y: Double,
        val width: Double,
        val height: Double,
        val angle: Double,
        val fontSize: Double,
        /** A font id, or a family name (a string `fontFamily`). */
        val fontFamily: Any,
        val lineHeight: Double,
        val textAlign: String,
        val verticalAlign: String,
        val strokeColor: String,
        val opacity: Double,
    )

    private class Session(
        val edit: EditText,
        val doc: ExcalidrawDocument,
        /** The existing text element, or null for a new one. */
        val textId: String?,
        /** The label's container. */
        val container: JSONObject?,
        /** For a new free text: the tap (its x, y as `newTextElement` gets them). */
        val at: Pair<Double, Double>?,
        val style: Style,
        /** Options for `createElement` (new text). */
        val createOpts: JSONObject,
    )

    private var session: Session? = null

    /** Whether a text is being edited. */
    val isOpen: Boolean get() = session != null

    /** The edit box, while open. */
    val editText: EditText? get() = session?.edit

    private fun parse(json: String?): JSONObject? {
        if (json == null) return null
        return try {
            JSONObject(json).takeUnless { it.optBoolean("isDeleted", false) }
        } catch (e: Exception) {
            null
        }
    }

    private fun JSONObject.num(key: String, fallback: Double): Double =
        if (has(key) && !isNull(key)) optDouble(key, fallback).takeUnless { it.isNaN() } ?: fallback else fallback

    private fun JSONObject.str(key: String, fallback: String): String =
        if (has(key) && !isNull(key)) (opt(key) as? String) ?: fallback else fallback

    private fun JSONObject.family(key: String): Any = when (val v = opt(key)) {
        is Number -> v.toInt()
        is String -> v
        else -> 5
    }

    /** Edits an existing text element (a label edits in its container). */
    fun editText(textId: String) {
        val doc = host.doc ?: return
        commit()
        val el = parse(host.guard { doc.elementJson(textId) }) ?: return
        if (el.optString("type") != "text") return
        val containerId = el.opt("containerId") as? String
        val container = containerId?.let { id -> parse(host.guard { doc.elementJson(id) }) }
        val style = Style(
            x = el.num("x", 0.0),
            y = el.num("y", 0.0),
            width = el.num("width", 0.0),
            height = el.num("height", 0.0),
            angle = el.num("angle", 0.0),
            fontSize = el.num("fontSize", 20.0),
            fontFamily = if (el.has("fontFamily")) el.family("fontFamily") else 5,
            lineHeight = el.num("lineHeight", 1.25),
            textAlign = el.str("textAlign", "left"),
            verticalAlign = el.str("verticalAlign", "top"),
            strokeColor = el.str("strokeColor", "#1e1e1e"),
            opacity = el.num("opacity", 100.0),
        )
        // upstream edits `originalText` (the unwrapped text) of a label.
        val value = (el.opt("originalText") as? String) ?: (el.opt("text") as? String) ?: ""
        open(Session(newEditText(), doc, textId, container, null, style, JSONObject()), value)
    }

    /** Edits a shape's label: its bound text, or a new one. */
    fun editLabel(containerId: String) {
        val doc = host.doc ?: return
        val container = parse(host.guard { doc.elementJson(containerId) }) ?: return
        val bound = container.optJSONArray("boundElements")?.let { arr ->
            (0 until arr.length()).mapNotNull { arr.optJSONObject(it) }.firstOrNull { it.optString("type") == "text" }
        }
        val boundId = bound?.optString("id")
        if (boundId != null && parse(host.guard { doc.elementJson(boundId) }) != null) {
            editText(boundId)
            return
        }
        commit()
        val item = currentItem(doc)
        // upstream's `startTextEditing` for a container: centered, middle.
        val style = newStyle(
            item,
            container.num("x", 0.0),
            container.num("y", 0.0),
            textAlign = "center",
            verticalAlign = "middle",
            angle = container.num("angle", 0.0),
        )
        open(Session(newEditText(), doc, null, container, null, style, newOpts(item, style)), "")
    }

    /**
     * Starts a new text at scene point ([x], [y]), as upstream's
     * `startTextEditing` without a container: the point is the `x`, `y`
     * given to `newTextElement`, which offsets them by the text's alignment
     * (`getTextElementPositionOffsets`): with the default left/top
     * alignment the point is the text's top-left; centered text is
     * centered on it.
     */
    fun startNewText(x: Double, y: Double) {
        val doc = host.doc ?: return
        commit()
        val item = currentItem(doc)
        val style = newStyle(item, x, y)
        open(Session(newEditText(), doc, null, null, x to y, style, newOpts(item, style)), "")
    }

    private fun currentItem(doc: ExcalidrawDocument): JSONObject =
        parse(host.guard { doc.currentItem() }) ?: JSONObject()

    private fun newStyle(
        item: JSONObject,
        x: Double,
        y: Double,
        textAlign: String? = null,
        verticalAlign: String = "top",
        angle: Double = 0.0,
    ): Style {
        val fontFamily = if (item.has("currentItemFontFamily")) item.family("currentItemFontFamily") else 5
        return Style(
            x = x,
            y = y,
            width = 0.0,
            height = 0.0,
            angle = angle,
            fontSize = item.num("currentItemFontSize", 20.0),
            fontFamily = fontFamily,
            lineHeight = TextEditorGeometry.lineHeightOf(fontFamily as? Int),
            textAlign = textAlign ?: item.str("currentItemTextAlign", "left"),
            verticalAlign = verticalAlign,
            strokeColor = item.str("currentItemStrokeColor", "#1e1e1e"),
            opacity = item.num("currentItemOpacity", 100.0),
        )
    }

    /** upstream's `startTextEditing` options for `newTextElement`. */
    private fun newOpts(item: JSONObject, style: Style): JSONObject = JSONObject().apply {
        put("x", style.x)
        put("y", style.y)
        put("strokeColor", style.strokeColor)
        for ((key, from) in listOf(
            "backgroundColor" to "currentItemBackgroundColor",
            "fillStyle" to "currentItemFillStyle",
            "strokeWidth" to "currentItemStrokeWidth",
            "strokeStyle" to "currentItemStrokeStyle",
            "roughness" to "currentItemRoughness",
        )) {
            if (item.has(from) && !item.isNull(from)) put(key, item.get(from))
        }
        put("opacity", style.opacity)
        put("fontSize", style.fontSize)
        put("fontFamily", style.fontFamily)
        put("textAlign", style.textAlign)
        put("verticalAlign", style.verticalAlign)
    }

    private fun newEditText(): EditText = object : EditText(host.context) {
        override fun onKeyPreIme(keyCode: Int, event: KeyEvent): Boolean {
            // The back key ends the editing (and hides the keyboard).
            if (keyCode == KeyEvent.KEYCODE_BACK && event.action == KeyEvent.ACTION_UP && session?.edit === this) {
                commit()
                return true
            }
            return super.onKeyPreIme(keyCode, event)
        }

        override fun onKeyDown(keyCode: Int, event: KeyEvent): Boolean {
            if (keyCode == KeyEvent.KEYCODE_ESCAPE ||
                (keyCode == KeyEvent.KEYCODE_ENTER && (event.isCtrlPressed || event.isMetaPressed))
            ) {
                commit()
                return true
            }
            return super.onKeyDown(keyCode, event)
        }
    }

    private fun open(s: Session, value: String) {
        val edit = s.edit
        edit.background = null
        edit.setPadding(0, 0, 0, 0)
        edit.includeFontPadding = false
        edit.inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        edit.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI
        edit.setHorizontallyScrolling(s.container == null)
        edit.gravity = when (s.style.textAlign) {
            "center" -> Gravity.CENTER_HORIZONTAL
            "right" -> Gravity.END
            else -> Gravity.START
        } or Gravity.TOP
        edit.setText(value)
        session = s
        host.frame.addView(edit, FrameLayout.LayoutParams(1, 1))
        edit.addTextChangedListener(object : android.text.TextWatcher {
            override fun beforeTextChanged(t: CharSequence?, a: Int, b: Int, c: Int) = Unit
            override fun onTextChanged(t: CharSequence?, a: Int, b: Int, c: Int) = Unit
            override fun afterTextChanged(e: android.text.Editable?) = layout()
        })
        edit.setOnFocusChangeListener { _, focused -> if (!focused && session === s) commit() }
        if (s.textId != null) host.setHidden(setOf(s.textId))
        layout()
        host.refresh()
        edit.requestFocus()
        if (s.textId != null) edit.selectAll()
        edit.post {
            if (session === s) {
                val imm = host.context.getSystemService(InputMethodManager::class.java)
                imm?.showSoftInput(edit, InputMethodManager.SHOW_IMPLICIT)
            }
        }
    }

    /**
     * upstream's `updateWysiwygStyle`: places and sizes the edit box over
     * the text, at the view's zoom. Called after the view moves.
     */
    fun layout() {
        val s = session ?: return
        val edit = s.edit
        val style = s.style
        val density = host.density.toDouble()
        val zoom = host.zoom
        val fontDp = style.fontSize * zoom
        val fontPx = (fontDp * density).toFloat()
        edit.setTextSize(TypedValue.COMPLEX_UNIT_PX, fontPx)
        val family = style.fontFamily
        val css = if (family is Int) TextEditorGeometry.fontFamilyCss(family) else TextEditorGeometry.fontFamilyCss(null, family as String)
        host.fonts.faces(css).firstOrNull { it.inRange('a'.code) }?.typeface?.let { if (edit.typeface !== it) edit.typeface = it }
        val lineHeightPx = fontPx * style.lineHeight
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            edit.lineHeight = maxOf(1, lineHeightPx.roundToInt())
        } else {
            val natural = edit.paint.getFontMetricsInt(null)
            edit.setLineSpacing((lineHeightPx - natural).toFloat(), 1f)
        }
        val color = CssColor.parse(style.strokeColor, Color.BLACK)
        edit.setTextColor(color)
        edit.alpha = (style.opacity / 100).toFloat().coerceIn(0f, 1f)

        val c = s.container
        val container = c?.let {
            TextEditorGeometry.Container(
                it.optString("type"),
                it.num("x", 0.0),
                it.num("y", 0.0),
                it.num("width", 0.0),
                it.num("height", 0.0),
            )
        }
        val unspecified = View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED)
        val contentW: Double
        val contentH: Double
        if (container != null) {
            val (bw, _) = TextEditorGeometry.labelBox(container.type, container.width, container.height)
            val w = maxOf(1, (maxOf(1.0, bw * zoom) * density).roundToInt())
            edit.measure(View.MeasureSpec.makeMeasureSpec(w, View.MeasureSpec.EXACTLY), unspecified)
            contentW = w / density
            contentH = edit.measuredHeight / density
        } else {
            val paint: Paint = edit.paint
            val lines = (edit.text?.toString() ?: "").split('\n')
            contentW = ceil(lines.maxOf { paint.measureText(it).toDouble() }) / density
            contentH = lines.size * lineHeightPx / density
        }
        val box = TextEditorGeometry.layout(
            zoom = zoom,
            toView = host::sceneToView,
            container = container,
            at = s.at,
            existing = s.textId != null,
            x = style.x,
            y = style.y,
            width = style.width,
            height = style.height,
            textAlign = style.textAlign,
            verticalAlign = style.verticalAlign,
            lineHeightPx = lineHeightPx / density,
            contentWidth = contentW,
            contentHeight = contentH,
        )
        val lp = edit.layoutParams as FrameLayout.LayoutParams
        val w = ceil(box.width * density).toInt()
        val h = ceil(box.height * density).toInt()
        if (lp.width != w || lp.height != h) {
            lp.width = w
            lp.height = h
            edit.layoutParams = lp
        }
        edit.translationX = (box.left * density).toFloat()
        edit.translationY = (box.top * density).toFloat()
        edit.pivotX = ((box.pivotX - box.left) * density).toFloat()
        edit.pivotY = ((box.pivotY - box.top) * density).toFloat()
        edit.rotation = Math.toDegrees(style.angle).toFloat()
    }

    /**
     * upstream's `handleSubmit`: applies the text, then selects it (a
     * label's container). Empty new text creates nothing; an emptied text
     * is deleted.
     */
    fun commit() {
        val s = session ?: return
        session = null
        val edit = s.edit
        val doc = s.doc
        edit.onFocusChangeListener = null
        val value = edit.text?.toString() ?: ""
        val before = host.guard { doc.elementsJson(true) }
        // As upstream's `onSubmit`, the selection is set before the edit that
        // makes the undo step (`select` joins the next step), so the text and
        // the selection undo together.
        fun select(id: String?) {
            if (id != null) host.guard { doc.select(listOf(id), false) }
        }
        val containerId = s.container?.optString("id")?.takeIf { it.isNotEmpty() }
        if (s.textId != null) {
            // a label's container stays selected even when its text is emptied
            select(containerId ?: if (value.isNotBlank()) s.textId else null)
            host.guard { doc.setText(s.textId, value) }
        } else if (value.isNotBlank()) {
            // (A new text left blank is never created, as upstream deletes it.)
            val opts = JSONObject(s.createOpts.toString()).put("text", value).toString()
            if (containerId != null) {
                // Created, then bound like the bind-text action: the creation
                // and the selection join the binding's undo step, as
                // upstream's one step for a new label.
                val id = host.guard { doc.createElement("text", opts, UndoCapture.EVENTUALLY) }
                if (id != null) {
                    select(containerId)
                    host.guard { doc.bindText(containerId, id) }
                }
            } else {
                // (`createElement` selects the new text.)
                host.guard { doc.createElement("text", opts, null) }
            }
        }
        host.setHidden(emptySet())
        // The edit box had the focus: give it back to the editor, so its
        // keys work at once, as upstream's `focusContainer`.
        val hadFocus = edit.hasFocus()
        val imm = host.context.getSystemService(InputMethodManager::class.java)
        imm?.hideSoftInputFromWindow(edit.windowToken, 0)
        host.frame.removeView(edit)
        if (hadFocus) host.focusEditor()
        if (doc === host.doc && host.guard { doc.elementsJson(true) } != before) host.changed()
        host.refresh()
    }
}
