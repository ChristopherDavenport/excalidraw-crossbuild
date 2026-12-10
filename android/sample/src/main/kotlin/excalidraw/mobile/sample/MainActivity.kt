package excalidraw.mobile.sample

import android.app.Activity
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.DashPathEffect
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import excalidraw.mobile.DisplayListMirror
import excalidraw.mobile.ExcalidrawCanvasRenderer
import excalidraw.mobile.ExcalidrawFonts
import excalidraw.mobile.SceneImages
import uniffi.excalidraw_ffi.Bounds
import uniffi.excalidraw_ffi.DisplayList
import uniffi.excalidraw_ffi.ExcalidrawDocument
import uniffi.excalidraw_ffi.PointerKind
import uniffi.excalidraw_ffi.PointerModifiers
import uniffi.excalidraw_ffi.Tool
import java.io.File

class MainActivity : Activity() {
    private lateinit var doc: ExcalidrawDocument
    private lateinit var status: TextView
    private val savedFile by lazy { File(filesDir, "sample.excalidraw") }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val fresh = intent.getBooleanExtra("fresh", false)
        val bytes = if (savedFile.exists() && !fresh) savedFile.readBytes() else assets.open("sample.excalidraw").use { it.readBytes() }
        doc = ExcalidrawDocument.open(bytes)

        status = TextView(this).apply { setPadding(24, 16, 24, 16); setTextColor(Color.DKGRAY) }
        val scene = SceneView(this, doc) { status.text = it }
        val save = Button(this).apply {
            text = "Save"
            setOnClickListener { save() }
        }
        val lasso = Button(this).apply {
            text = "Lasso"
            setOnClickListener {
                scene.lasso = !scene.lasso
                text = if (scene.lasso) "Move" else "Lasso"
            }
        }
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setBackgroundColor(0xFFF1F3F5.toInt())
            addView(save)
            addView(lasso)
            addView(status)
        }
        setContentView(
            FrameLayout(this).apply {
                addView(scene)
                addView(bar, FrameLayout.LayoutParams(-1, -2, Gravity.BOTTOM))
            },
        )
        status.text = "${doc.elementIds().size} elements. Drag an element to move it."
    }

    private fun save() {
        savedFile.writeText(doc.toJson(false))
        status.text = "Saved ${savedFile.length()} bytes to ${savedFile.path}"
        Log.i("ExcalidrawSample", status.text.toString())
    }
}

/**
 * Draws the document; dragging an element moves it through the API,
 * dragging elsewhere pans, and two fingers zoom. In [lasso] mode a finger
 * draws a lasso with the document's lasso tool (`Tool.LASSO` and the
 * pointer API), which selects what it encloses.
 */
class SceneView(
    context: Context,
    private val doc: ExcalidrawDocument,
    private val onStatus: (String) -> Unit,
) : View(context) {
    private val renderer = ExcalidrawCanvasRenderer(
        ExcalidrawFonts(context.cacheDir),
        SceneImages.fromDocument(doc),
    ).apply { screenDensity = context.resources.displayMetrics.density }
    private val view = Matrix()
    private val inverse = Matrix()
    private var selected: String? = null
    private var lastScene: FloatArray? = null
    private var lastScreen: FloatArray? = null
    private val selectionPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        color = 0xFF6965DB.toInt()
        strokeWidth = 2f
        pathEffect = DashPathEffect(floatArrayOf(8f, 6f), 0f)
    }

    /** The lasso trail: upstream's selection colour, dashed, filled faintly. */
    private val lassoStroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        color = 0xFF6965DB.toInt()
        strokeWidth = 1.5f
        pathEffect = DashPathEffect(floatArrayOf(7f, 7f), 0f)
    }
    private val lassoFill = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.FILL
        color = 0x0D6965DB
    }
    private val noModifiers = PointerModifiers(shift = false, ctrlOrCmd = false, alt = false)

    /** Touches draw a lasso instead of moving and panning. */
    var lasso = false
        set(value) {
            field = value
            selected = null
            doc.setActiveTool(if (value) Tool.LASSO else Tool.SELECTION, false)
            invalidate()
        }

    init {
        val density = resources.displayMetrics.density
        view.setScale(density * 0.85f, density * 0.85f)
        view.postTranslate(24 * density, 48 * density)
    }

    /**
     * The document's display list as a session sends it: each [refresh]
     * brings over only the items that changed (the dragged element), and the
     * mirror keeps the others as they were, so [renderer] draws them from
     * its bitmaps ([ExcalidrawCanvasRenderer.drawBitmaps]).
     */
    private val session = doc.displayListSession(false)
    private val mirror = DisplayListMirror()

    /**
     * What is drawn: only the elements on screen. Refreshed with [refresh]
     * whenever the document or the view transform ([view]) or size changes,
     * so that elements panned into view appear.
     */
    private val list: DisplayList get() = mirror.list

    /**
     * The part of the scene on screen, in scene coordinates: the view's
     * rectangle mapped through the inverse of [view]. Null (the whole scene)
     * before the view is laid out.
     */
    private fun visibleScene(): Bounds? {
        if (width == 0 || height == 0) return null
        view.invert(inverse)
        val r = RectF(0f, 0f, width.toFloat(), height.toFloat())
        inverse.mapRect(r)
        return Bounds(r.left.toDouble(), r.top.toDouble(), r.right.toDouble(), r.bottom.toDouble())
    }

    private fun refresh() {
        mirror.update(session, visibleScene())
    }

    init {
        refresh()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        refresh()
    }

    override fun onDraw(canvas: Canvas) {
        canvas.save()
        canvas.concat(view)
        renderer.drawBitmaps(canvas, list, view, zooming)
        if (lasso) drawLasso(canvas)
        selected?.let { id ->
            list.items.firstOrNull { it.elementId == id }?.let { item ->
                val r = ExcalidrawCanvasRenderer.localBounds(item, RectF())
                r.inset(-6f, -6f)
                canvas.save()
                canvas.concat(ExcalidrawCanvasRenderer.itemMatrix(item))
                canvas.drawRect(r, selectionPaint)
                canvas.restore()
            }
        }
        canvas.restore()
    }

    /** The lasso's trail while it is drawn, and the elements it selected. */
    private fun drawLasso(canvas: Canvas) {
        val scale = view.mapRadius(1f)
        doc.lassoPath()?.takeIf { it.size > 1 }?.let { points ->
            val path = Path()
            path.moveTo(points[0].x.toFloat(), points[0].y.toFloat())
            for (p in points.drop(1)) path.lineTo(p.x.toFloat(), p.y.toFloat())
            canvas.drawPath(path, lassoFill)
            lassoStroke.strokeWidth = 1.5f / scale
            canvas.drawPath(path, lassoStroke)
        }
        val ids = doc.selection().elementIds.toSet()
        selectionPaint.strokeWidth = 2f / scale
        for (item in list.items) {
            if (item.elementId !in ids) continue
            val r = ExcalidrawCanvasRenderer.localBounds(item, RectF())
            r.inset(-6f / scale, -6f / scale)
            canvas.save()
            canvas.concat(ExcalidrawCanvasRenderer.itemMatrix(item))
            canvas.drawRect(r, selectionPaint)
            canvas.restore()
        }
        selectionPaint.strokeWidth = 2f
    }

    /** A touch in [lasso] mode: the document's pointer API does the rest. */
    private fun onLassoTouch(e: MotionEvent, p: FloatArray) {
        val (x, y) = p[0].toDouble() to p[1].toDouble()
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> doc.pointerDown(x, y, PointerKind.TOUCH, noModifiers, 0.5)
            MotionEvent.ACTION_MOVE -> doc.pointerMove(x, y, noModifiers, 0.5)
            MotionEvent.ACTION_UP -> {
                val n = doc.pointerUp(x, y, noModifiers).selection.elementIds.size
                onStatus("Lasso selected $n element" + if (n == 1) "" else "s")
            }
            MotionEvent.ACTION_CANCEL -> doc.pointerCancel(x, y)
        }
        invalidate()
    }

    /**
     * A pinch is under way: the bitmaps are drawn scaled rather than made
     * again at every step, until 300 ms after the last one (upstream's
     * `shouldCacheIgnoreZoom`).
     */
    private var zooming = false
    private val endZoom = Runnable {
        zooming = false
        invalidate()
    }

    private val scaleDetector = ScaleGestureDetector(
        context,
        object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
            override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
                // a pinch, not a drag: let go of the element
                selected = null
                return true
            }

            override fun onScale(detector: ScaleGestureDetector): Boolean {
                view.postScale(detector.scaleFactor, detector.scaleFactor, detector.focusX, detector.focusY)
                zooming = true
                removeCallbacks(endZoom)
                postDelayed(endZoom, 300)
                refresh()
                invalidate()
                return true
            }
        },
    )

    private fun toScene(e: MotionEvent): FloatArray {
        view.invert(inverse)
        val p = floatArrayOf(e.x, e.y)
        inverse.mapPoints(p)
        return p
    }

    override fun onTouchEvent(e: MotionEvent): Boolean {
        scaleDetector.onTouchEvent(e)
        if (e.pointerCount > 1 || scaleDetector.isInProgress) {
            // two fingers: the pan resumes from wherever the remaining finger is
            lastScreen = null
            return true
        }
        val p = toScene(e)
        if (lasso) {
            onLassoTouch(e, p)
            return true
        }
        when (e.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                val hit = ExcalidrawCanvasRenderer.hitTest(list, p[0].toDouble(), p[1].toDouble())
                // a bound label moves with its container: drag the container
                selected = hit?.elementId?.let { containerOf(it) ?: it }
                lastScene = p
                lastScreen = floatArrayOf(e.x, e.y)
                onStatus(selected?.let { "Selected ${type(it)} $it" } ?: "Nothing here: panning")
                invalidate()
            }
            MotionEvent.ACTION_MOVE -> {
                val id = selected
                if (id != null) {
                    val last = lastScene!!
                    doc.moveElements(listOf(id), (p[0] - last[0]).toDouble(), (p[1] - last[1]).toDouble())
                    lastScene = p
                    refresh()
                } else {
                    val last = lastScreen ?: floatArrayOf(e.x, e.y)
                    view.postTranslate(e.x - last[0], e.y - last[1])
                    lastScreen = floatArrayOf(e.x, e.y)
                    // the visible part of the scene changed
                    refresh()
                }
                invalidate()
            }
            MotionEvent.ACTION_UP -> {
                selected?.let { id ->
                    val frame = doc.dropElements(listOf(id), p[0].toDouble(), p[1].toDouble())
                    refresh()
                    val json = doc.elementJson(id).orEmpty()
                    val x = Regex("\"x\":(-?[0-9.]+)").find(json)?.groupValues?.get(1)
                    val y = Regex("\"y\":(-?[0-9.]+)").find(json)?.groupValues?.get(1)
                    onStatus("Moved ${type(id)} to ($x, $y)" + (frame?.let { " into frame $it" } ?: ""))
                    Log.i("ExcalidrawSample", "moved $id to ($x, $y)")
                }
                invalidate()
            }
        }
        return true
    }

    private fun type(id: String) = Regex("\"type\":\"(\\w+)\"").find(doc.elementJson(id).orEmpty())?.groupValues?.get(1)

    private fun containerOf(id: String): String? =
        Regex("\"containerId\":\"([^\"]+)\"").find(doc.elementJson(id).orEmpty())?.groupValues?.get(1)
}
