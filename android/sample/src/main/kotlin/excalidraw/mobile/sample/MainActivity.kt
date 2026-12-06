package excalidraw.mobile.sample

import android.app.Activity
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.DashPathEffect
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RectF
import android.os.Bundle
import android.util.Log
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.TextView
import excalidraw.mobile.ExcalidrawCanvasRenderer
import excalidraw.mobile.ExcalidrawFonts
import excalidraw.mobile.SceneImages
import uniffi.excalidraw_ffi.DisplayList
import uniffi.excalidraw_ffi.ExcalidrawDocument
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
        val bar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            setBackgroundColor(0xFFF1F3F5.toInt())
            addView(save)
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

/** Draws the document; dragging an element moves it through the API, dragging elsewhere pans. */
class SceneView(
    context: Context,
    private val doc: ExcalidrawDocument,
    private val onStatus: (String) -> Unit,
) : View(context) {
    private val renderer = ExcalidrawCanvasRenderer(
        ExcalidrawFonts(context.cacheDir),
        SceneImages.fromSceneJson(doc.toJson(false)),
    )
    private var list: DisplayList = doc.displayList(false)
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

    init {
        val density = resources.displayMetrics.density
        view.setScale(density * 0.85f, density * 0.85f)
        view.postTranslate(24 * density, 48 * density)
    }

    override fun onDraw(canvas: Canvas) {
        canvas.save()
        canvas.concat(view)
        renderer.draw(canvas, list)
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

    private fun toScene(e: MotionEvent): FloatArray {
        view.invert(inverse)
        val p = floatArrayOf(e.x, e.y)
        inverse.mapPoints(p)
        return p
    }

    override fun onTouchEvent(e: MotionEvent): Boolean {
        val p = toScene(e)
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
                    list = doc.displayList(false)
                } else {
                    val last = lastScreen!!
                    view.postTranslate(e.x - last[0], e.y - last[1])
                    lastScreen = floatArrayOf(e.x, e.y)
                }
                invalidate()
            }
            MotionEvent.ACTION_UP -> {
                selected?.let { id ->
                    val frame = doc.dropElements(listOf(id), p[0].toDouble(), p[1].toDouble())
                    list = doc.displayList(false)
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
