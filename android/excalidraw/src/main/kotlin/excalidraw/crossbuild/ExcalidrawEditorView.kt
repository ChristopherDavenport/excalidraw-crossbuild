package excalidraw.crossbuild

import android.content.Context
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.RectF
import android.util.AttributeSet
import android.util.Log
import android.view.MotionEvent
import android.widget.FrameLayout
import uniffi.excalidraw_crossbuild_ffi.Bounds
import uniffi.excalidraw_crossbuild_ffi.DisplayListSession
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import uniffi.excalidraw_crossbuild_ffi.FormFactor
import uniffi.excalidraw_crossbuild_ffi.PointerKind
import uniffi.excalidraw_crossbuild_ffi.PointerModifiers
import uniffi.excalidraw_crossbuild_ffi.TextEditTarget
import uniffi.excalidraw_crossbuild_ffi.Tool

/**
 * A ready-made editor: the native counterpart of the web `<excalidraw-editor>`
 * (web/packages/excalidraw-crossbuild-lit/src/excalidraw-editor.ts). It draws
 * [doc] with [ExcalidrawCanvasRenderer.drawBitmaps] and the selection,
 * handles, snap lines and lasso with [ExcalidrawOverlayRenderer], and sends
 * touches, pen and mouse to the document's pointer API (`pointerDown` /
 * `pointerMove` / `pointerUp` / `pointerCancel`). Two fingers pan and zoom;
 * a double tap goes to `doubleTap`.
 *
 * Coordinates: [zoom] is scene units per dp, and [scrollX] / [scrollY] are
 * the scene point at the view's top left, as the web view's CSS pixels.
 *
 * Text is edited in the view ([textEditor], a [TextEditorController]): a
 * double tap on a text or shape, a sticky note drawn, or a tap with the
 * [textTool] opens an `EditText` over the canvas. The view is a
 * [FrameLayout] (drawing its own content, `setWillNotDraw(false)`) so that
 * it can host that `EditText` as a child, over what it draws; add no other
 * children.
 */
class ExcalidrawEditorView @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
) : FrameLayout(context, attrs) {
    private val density = resources.displayMetrics.density
    private val fonts = ExcalidrawFonts(context.cacheDir)

    init {
        setWillNotDraw(false)
        isFocusable = true
        isFocusableInTouchMode = true
    }

    /** Elements not drawn: the text being edited. */
    private var hiddenElementIds: Set<String> = emptySet()

    /** The text editor (an `EditText` child while a text is edited). */
    val textEditor: TextEditorController = TextEditorController(object : TextEditorController.Host {
        override val doc: ExcalidrawDocument? get() = this@ExcalidrawEditorView.doc
        override val context: Context get() = this@ExcalidrawEditorView.context
        override val frame: FrameLayout get() = this@ExcalidrawEditorView
        override val zoom: Double get() = zoomValue
        override val density: Float get() = this@ExcalidrawEditorView.density
        override fun sceneToView(x: Double, y: Double): Pair<Double, Double> =
            ((x - this@ExcalidrawEditorView.scrollX) * zoomValue) to ((y - this@ExcalidrawEditorView.scrollY) * zoomValue)
        override val fonts: ExcalidrawFonts get() = this@ExcalidrawEditorView.fonts
        override fun setHidden(ids: Set<String>) {
            hiddenElementIds = ids
        }
        override fun <T> guard(run: () -> T): T? = this@ExcalidrawEditorView.guard(run)
        override fun changed() {
            onChange?.invoke()
        }
        override fun refresh() = this@ExcalidrawEditorView.refresh()
        override fun focusEditor() {
            requestFocus()
        }
    })

    /** The document edited. Setting it frames nothing: call [resetView] or [zoomToFit]. */
    var doc: ExcalidrawDocument? = null
        set(value) {
            if (field === value) return
            // The text editor closes, committing to the document it edits.
            textEditor.commit()
            field = value
            formFactor = null
            dropSession()
            val images = value?.let { SceneImages.fromDocument(it) }
            renderer = ExcalidrawCanvasRenderer(fonts, images ?: ImageSource { null }).apply { screenDensity = density }
            overlay = ExcalidrawOverlayRenderer(images).apply { screenDensity = density }
            pointerId = null
            touches.clear()
            pinch = null
            value?.let { d -> guard { d.setActiveTool(tool, toolLocked) } }
            syncDocView()
            refresh()
        }

    /** The active tool. Drawing ends back at [Tool.SELECTION] unless [toolLocked]. Setting it ends [textTool]. */
    var tool: Tool = Tool.SELECTION
        set(value) {
            textTool = false
            if (field == value) return
            field = value
            doc?.let { d -> guard { d.setActiveTool(value, toolLocked) } }
            onToolChange?.invoke(value)
            invalidate()
        }

    /**
     * The text tool, which is not a core tool (as the web editor's "text"):
     * the document keeps [Tool.SELECTION] while a tap starts a new text at
     * the tap ([TextEditorController.startNewText]). It ends after that tap
     * unless [toolLocked].
     */
    var textTool: Boolean = false
        set(value) {
            if (field == value) return
            if (value) tool = Tool.SELECTION
            field = value
            onTextToolChange?.invoke(value)
            invalidate()
        }

    /** Called when [textTool] changes. */
    var onTextToolChange: ((Boolean) -> Unit)? = null

    /** Keeps [tool] after each drawing. */
    var toolLocked: Boolean = false
        set(value) {
            field = value
            doc?.let { d -> guard { d.setActiveTool(tool, value) } }
        }

    /** Draws the dark theme. */
    var dark: Boolean = false
        set(value) {
            if (field == value) return
            field = value
            dropSession()
            refresh()
        }

    /** Scene units to dp (1 = 100 %), clamped to upstream's limits. */
    var zoom: Double
        get() = zoomValue
        set(value) = setView(value, scrollX, scrollY)
    private var zoomValue = 1.0

    /** The scene x at the view's left edge. */
    var scrollX: Double = 0.0
        private set

    /** The scene y at the view's top edge. */
    var scrollY: Double = 0.0
        private set

    /** Called after the document's elements changed through this view. */
    var onChange: (() -> Unit)? = null

    /** Called when the active tool changes (also when the document changes it, after a drawing). */
    var onToolChange: ((Tool) -> Unit)? = null

    /**
     * Called when the document says to open a text editor (a double tap, a
     * sticky note drawn, a tap with [textTool]); returning true means the
     * app edits the text itself, and [textEditor] stays closed.
     */
    var onEditText: ((TextEditTarget) -> Boolean)? = null

    /** Called with an error the document threw; it is logged either way. */
    var onError: ((Throwable) -> Unit)? = null

    private var renderer = ExcalidrawCanvasRenderer(fonts).apply { screenDensity = density }
    private var overlay = ExcalidrawOverlayRenderer(null).apply { screenDensity = density }
    private var session: DisplayListSession? = null
    private val mirror = DisplayListMirror()
    private val view = Matrix()
    private val inverse = Matrix()

    /** The pointer whose gesture goes to the document, and its kind. */
    private var pointerId: Int? = null
    private var lastPointerKind: PointerKind = PointerKind.TOUCH

    /** The scene point of the gesture's last pointer event. */
    private var lastPoint: Pair<Double, Double>? = null

    /** The elements' JSON before the gesture in progress, to detect edits. */
    private var before: String? = null

    /** Touch pointers down, by id: view coordinates in dp. */
    private val touches = LinkedHashMap<Int, Pair<Double, Double>>()
    private var pinch: EditorInput.Pinch? = null

    /** The pointer of a tap with the [textTool]. */
    private var textPointer: Int? = null

    /** The last tap (time, dp point), for a double tap. */
    private var lastTap: Triple<Long, Double, Double>? = null

    private var formFactor: FormFactor? = null

    /** A zoom gesture is under way: bitmaps are drawn scaled (upstream's `shouldCacheIgnoreZoom`). */
    private var zooming = false
    private val endZoom = Runnable {
        zooming = false
        invalidate()
    }

    // ---- public API ----

    /** Sets zoom and scroll. */
    fun scrollTo(scrollX: Double, scrollY: Double, zoom: Double = this.zoom) = setView(zoom, scrollX, scrollY)

    /** 100 %, the scene origin at the top left. */
    fun resetView() = setView(1.0, 0.0, 0.0)

    /** Frames the scene's elements, never above 100 % (the web view's `fitNow`). */
    fun zoomToFit(padding: Double = 30.0) {
        val d = doc ?: return
        val w = width / density.toDouble()
        val h = height / density.toDouble()
        val list = guard { d.displayList(dark, null) } ?: return
        if (list.items.isEmpty() || w <= 0 || h <= 0) return resetView()
        val all = RectF()
        val r = RectF()
        for ((i, item) in list.items.withIndex()) {
            ExcalidrawCanvasRenderer.localBounds(item, r)
            ExcalidrawCanvasRenderer.itemMatrix(item).mapRect(r)
            if (i == 0) all.set(r) else all.union(r)
        }
        val bw = maxOf(all.width().toDouble(), 1.0)
        val bh = maxOf(all.height().toDouble(), 1.0)
        val z = minOf(1.0, maxOf(EditorInput.MIN_ZOOM, minOf((w - 2 * padding) / bw, (h - 2 * padding) / bh)))
        setView(z, all.centerX() - w / (2 * z), all.centerY() - h / (2 * z))
    }

    /** Undoes the last change. */
    fun undo(): Boolean = edit { doc?.undo() } == true

    /** Redoes the last undone change. */
    fun redo(): Boolean = edit { doc?.redo() } == true

    /** Deletes the selected elements. */
    fun deleteSelection() {
        edit { doc?.deleteElements(null) }
    }

    /** Redraws after a change made to [doc] outside the view. */
    fun refresh() {
        val d = doc
        if (d != null) {
            val s = session ?: guard { d.displayListSession(dark) }?.also { session = it }
            if (s != null) guard { mirror.update(s, visibleScene()) }
        }
        invalidate()
    }

    // ---- view ----

    private fun setView(zoom: Double, scrollX: Double, scrollY: Double) {
        zoomValue = EditorInput.clampZoom(zoom)
        this.scrollX = scrollX
        this.scrollY = scrollY
        syncDocView()
        refresh()
        textEditor.layout()
    }

    private val current get() = EditorInput.View(zoomValue, scrollX, scrollY)

    private fun updateMatrix() {
        view.setTranslate(-scrollX.toFloat(), -scrollY.toFloat())
        val s = (zoomValue * density).toFloat()
        view.postScale(s, s)
    }

    /** The part of the scene on screen, in scene coordinates. */
    private fun visibleScene(): Bounds? {
        if (width == 0 || height == 0) return null
        val (x1, y1) = current.toScene(0.0, 0.0)
        val (x2, y2) = current.toScene(width / density.toDouble(), height / density.toDouble())
        return Bounds(x1, y1, x2, y2)
    }

    /** Tells the document the viewport size, zoom and form factor (the web editor's `syncDocView`). */
    private fun syncDocView() {
        val d = doc ?: return
        val w = width / density.toDouble()
        val h = height / density.toDouble()
        if (w <= 0 || h <= 0) return
        guard { d.setViewportSize(w, h) }
        guard { d.setZoom(zoomValue) }
        val touch = resources.configuration.touchscreen != Configuration.TOUCHSCREEN_NOTOUCH
        val form = EditorInput.formFactorOf(w, h, touch)
        if (form != formFactor) {
            formFactor = form
            guard { d.setFormFactor(form) }
        }
    }

    private fun dropSession() {
        session?.close()
        session = null
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        syncDocView()
        refresh()
        textEditor.layout()
    }

    override fun onDetachedFromWindow() {
        super.onDetachedFromWindow()
        removeCallbacks(endZoom)
        zooming = false
    }

    override fun onDraw(canvas: Canvas) {
        val d = doc ?: return
        updateMatrix()
        canvas.save()
        canvas.concat(view)
        val list = mirror.list
        val hidden = hiddenElementIds
        val shown = if (hidden.isEmpty()) list else list.copy(items = list.items.filter { it.elementId !in hidden })
        renderer.drawBitmaps(canvas, shown, view, zooming)
        guard { overlay.draw(canvas, d, view, lastPointerKind, dark) }
        canvas.restore()
    }

    // ---- input ----

    private fun toScene(px: Float, py: Float): Pair<Double, Double> =
        current.toScene(px / density.toDouble(), py / density.toDouble())

    private fun <T> guard(run: () -> T): T? = try {
        run()
    } catch (e: Exception) {
        Log.w("ExcalidrawEditorView", "document error", e)
        onError?.invoke(e)
        null
    }

    /** Runs an edit, and calls [onChange] if the elements' JSON changed (the web editor's `edit`). */
    private fun <T> edit(run: () -> T): T? {
        val d = doc ?: return null
        val old = guard { d.elementsJson(true) }
        val result = guard(run)
        if (guard { d.elementsJson(true) } != old) onChange?.invoke()
        refresh()
        return result
    }

    override fun onTouchEvent(e: MotionEvent): Boolean {
        val d = doc ?: return false
        val i = e.actionIndex
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> pointerDown(d, e, i)
            MotionEvent.ACTION_MOVE -> pointerMove(d, e)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> pointerUp(d, e, i)
            MotionEvent.ACTION_CANCEL -> {
                pointerCancel(d, e)
                touches.clear()
                pinch = null
            }
        }
        return true
    }

    private fun pointerDown(d: ExcalidrawDocument, e: MotionEvent, i: Int) {
        val id = e.getPointerId(i)
        val kind = EditorInput.pointerKindOf(e.getToolType(i))
        if (kind == PointerKind.MOUSE && e.buttonState != 0 && e.buttonState and MotionEvent.BUTTON_PRIMARY == 0) return
        parent?.requestDisallowInterceptTouchEvent(true)
        // A press outside the edit box ends the text editing first.
        if (textEditor.isOpen) {
            textEditor.commit()
            requestFocus()
        }
        if (kind == PointerKind.TOUCH) {
            touches[id] = e.getX(i) / density.toDouble() to e.getY(i) / density.toDouble()
            if (touches.size >= 2) {
                startPinch(d, e, i)
                return
            }
        }
        if (pointerId != null || textPointer != null) return
        if (textTool) {
            // The text tool's tap is not forwarded to the document.
            textPointer = id
            return
        }
        pointerId = id
        lastPointerKind = kind
        val (x, y) = toScene(e.getX(i), e.getY(i))
        lastPoint = x to y
        before = guard { d.elementsJson(true) }
        guard { d.pointerDown(x, y, kind, EditorInput.modifiersOf(e.metaState), EditorInput.pressureOf(kind, e.getPressure(i))) }
        refresh()
    }

    private fun pointerMove(d: ExcalidrawDocument, e: MotionEvent) {
        for (j in 0 until e.pointerCount) {
            val id = e.getPointerId(j)
            if (touches.containsKey(id)) touches[id] = e.getX(j) / density.toDouble() to e.getY(j) / density.toDouble()
        }
        if (pinch != null) {
            movePinch()
            return
        }
        val id = pointerId ?: return
        val j = e.findPointerIndex(id)
        if (j < 0) return
        val modifiers = EditorInput.modifiersOf(e.metaState)
        // the samples since the last event, then the current one
        for (h in 0 until e.historySize) {
            val (x, y) = toScene(e.getHistoricalX(j, h), e.getHistoricalY(j, h))
            guard { d.pointerMove(x, y, modifiers, EditorInput.pressureOf(lastPointerKind, e.getHistoricalPressure(j, h))) }
        }
        val (x, y) = toScene(e.getX(j), e.getY(j))
        lastPoint = x to y
        guard { d.pointerMove(x, y, modifiers, EditorInput.pressureOf(lastPointerKind, e.getPressure(j))) }
        refresh()
    }

    private fun pointerUp(d: ExcalidrawDocument, e: MotionEvent, i: Int) {
        val id = e.getPointerId(i)
        val wasPinch = pinch != null
        releaseTouch(id)
        if (id == textPointer) {
            textPointer = null
            if (wasPinch) return
            // upstream's text tool: a tap starts a text there; the tool then
            // returns to selection unless locked.
            val (x, y) = toScene(e.getX(i), e.getY(i))
            if (!toolLocked) textTool = false
            editText(TextEditTarget(textId = null, containerId = null, x = x, y = y))
            return
        }
        if (id != pointerId || wasPinch) return
        pointerId = null
        val (x, y) = toScene(e.getX(i), e.getY(i))
        val result = guard { d.pointerUp(x, y, EditorInput.modifiersOf(e.metaState)) }
        var editLabel: String? = null
        if (result != null) {
            if (result.activeTool.tool != tool) tool = result.activeTool.tool
            editLabel = result.editTextInContainer
        }
        finishGesture()
        if (editLabel != null) {
            editText(TextEditTarget(textId = null, containerId = editLabel, x = x, y = y))
        } else if (tool == Tool.SELECTION) {
            // A double tap: two taps within 300 ms and 30 dp.
            val vx = e.getX(i) / density.toDouble()
            val vy = e.getY(i) / density.toDouble()
            val last = lastTap
            if (last != null && EditorInput.isDoubleTap(last.first, last.second, last.third, e.eventTime, vx, vy)) {
                lastTap = null
                doubleTap(d, x, y, EditorInput.modifiersOf(e.metaState))
            } else {
                lastTap = Triple(e.eventTime, vx, vy)
            }
        }
    }

    /** Opens [textEditor] on [target], unless [onEditText] takes it. */
    private fun editText(target: TextEditTarget) {
        if (onEditText?.invoke(target) == true) return
        val textId = target.textId
        val containerId = target.containerId
        when {
            textId != null -> textEditor.editText(textId)
            containerId != null -> textEditor.editLabel(containerId)
            else -> textEditor.startNewText(target.x, target.y)
        }
    }

    private fun pointerCancel(d: ExcalidrawDocument, e: MotionEvent) {
        textPointer = null
        if (pointerId == null) return
        pointerId = null
        val (x, y) = lastPoint ?: toScene(e.x, e.y)
        guard { d.pointerCancel(x, y) }
        finishGesture()
    }

    /**
     * upstream's `handleCanvasDoubleClick`, in the core (`doubleTap`): it
     * opens a line editor or enters a group itself, and says which text to
     * edit, which opens [textEditor] (or goes to [onEditText]).
     */
    private fun doubleTap(d: ExcalidrawDocument, x: Double, y: Double, modifiers: PointerModifiers) {
        val old = guard { d.elementsJson(true) }
        val outcome = guard { d.doubleTap(x, y, modifiers) }
        if (guard { d.elementsJson(true) } != old) onChange?.invoke()
        refresh()
        outcome?.editText?.let { editText(it) }
    }

    /**
     * A second finger went down: upstream's `updateGestureOnPointerDown`, as
     * the web editor's `startPinch`. The first finger's gesture ends where it
     * is: a drawing as the core ends it for a second pointer down (nothing is
     * drawn), a selection gesture as a cancel. Then the two fingers pan and
     * zoom, and nothing reaches the document until every finger is up.
     */
    private fun startPinch(d: ExcalidrawDocument, e: MotionEvent, i: Int) {
        if (pointerId != null && touches.size == 2) {
            pointerId = null
            val (x, y) = toScene(e.getX(i), e.getY(i))
            val modifiers = EditorInput.modifiersOf(e.metaState)
            if (tool != Tool.SELECTION && tool != Tool.LASSO) {
                guard { d.pointerDown(x, y, PointerKind.TOUCH, modifiers, 0.5) }
            }
            val (lx, ly) = lastPoint ?: (x to y)
            guard { d.pointerCancel(lx, ly) }
            guard { d.activeTool().tool }?.let { if (it != tool) tool = it }
            finishGesture()
        }
        if (touches.size != 2) return
        if (textPointer != null) textPointer = null
        val (a, b) = touches.values.toList()
        pinch = EditorInput.Pinch(a.first, a.second, b.first, b.second, zoomValue)
    }

    private fun movePinch() {
        val p = pinch ?: return
        if (touches.size != 2) return
        val (a, b) = touches.values.toList()
        val next = p.move(current, a.first, a.second, b.first, b.second)
        zooming = true
        removeCallbacks(endZoom)
        postDelayed(endZoom, 300)
        setView(next.zoom, next.scrollX, next.scrollY)
    }

    /** A touch ended; the pinch ends with the last finger. */
    private fun releaseTouch(id: Int) {
        if (touches.remove(id) == null) return
        if (touches.isEmpty()) pinch = null
    }

    /** Calls [onChange] if the gesture edited elements. */
    private fun finishGesture() {
        val d = doc
        val old = before
        before = null
        if (d != null && old != null && guard { d.elementsJson(true) } != old) onChange?.invoke()
        refresh()
    }

    /**
     * A mouse or pen moved with no button down: the line being placed point
     * by point follows it, and the line editor highlights the point under it
     * (both in the core's `pointerMove`).
     */
    override fun onHoverEvent(e: MotionEvent): Boolean {
        val d = doc ?: return super.onHoverEvent(e)
        if (e.actionMasked != MotionEvent.ACTION_HOVER_MOVE || pointerId != null) return super.onHoverEvent(e)
        val kind = EditorInput.pointerKindOf(e.getToolType(0))
        if (kind == PointerKind.TOUCH) return super.onHoverEvent(e)
        if (guard { d.isPlacingPoints() || d.lineEditor() != null } == true) {
            lastPointerKind = kind
            val (x, y) = toScene(e.x, e.y)
            guard { d.pointerMove(x, y, EditorInput.modifiersOf(e.metaState), 0.5) }
            refresh()
        }
        return true
    }
}
