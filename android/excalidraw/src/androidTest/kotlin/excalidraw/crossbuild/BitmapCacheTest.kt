package excalidraw.crossbuild

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.services.storage.TestStorage
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_crossbuild_ffi.DisplayList
import uniffi.excalidraw_crossbuild_ffi.DrawPrimitive
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import kotlin.math.abs
import kotlin.math.max

/**
 * [ExcalidrawCanvasRenderer.drawBitmaps] against [ExcalidrawCanvasRenderer.draw]:
 * on every golden render scene (assets from :jvm-tests:renderReferences) and
 * one built here, at the export's scale and zoomed out, before and after an
 * edit, the bitmap-cached drawing must pass the conformance rule against the
 * direct one (a pixel differs when a channel differs by more than 64 from
 * every pixel within 1 px; at most 0.15 % may). The first draw makes no
 * bitmap and is identical. Mismatches are written to render-compare/bitmaps-*.png.
 */
@RunWith(AndroidJUnit4::class)
class BitmapCacheTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val assets = instrumentation.context.assets
    private val fonts = ExcalidrawFonts(instrumentation.targetContext.cacheDir)

    private fun element(id: String, type: String, x: Double, y: Double, w: Double, h: Double) = JSONObject()
        .put("id", id).put("type", type).put("x", x).put("y", y).put("width", w).put("height", h)
        .put("strokeColor", "#1e1e1e").put("backgroundColor", "#a5d8ff").put("fillStyle", "hachure")
        .put("strokeWidth", 2).put("roughness", 1).put("opacity", 100).put("seed", id.hashCode())

    /** Rotation (0.4 and a right angle), opacity, text, dashes, a line drawn up and left. */
    private fun codedScene(): ByteArray {
        val els = JSONArray()
            .put(element("rect", "rectangle", 20.3, 20.7, 200.0, 120.0).put("angle", 0.4))
            .put(element("square", "rectangle", 300.5, 300.25, 80.0, 60.0).put("angle", Math.PI / 2))
            .put(element("ellipse", "ellipse", 260.0, 40.0, 160.0, 100.0).put("opacity", 40).put("fillStyle", "solid"))
            .put(element("diamond", "diamond", 60.0, 200.0, 140.0, 140.0).put("strokeStyle", "dashed").put("fillStyle", "cross-hatch"))
            .put(
                element("text", "text", 260.0, 220.0, 160.0, 50.0).put("text", "Hello, bitmap\ncache ✓")
                    .put("originalText", "Hello, bitmap\ncache ✓").put("fontSize", 20).put("fontFamily", 5)
                    .put("textAlign", "center").put("verticalAlign", "top").put("lineHeight", 1.25),
            )
            .put(
                element("line", "line", 500.0, 500.0, 300.0, 300.0).put("roughness", 0)
                    .put("points", JSONArray().put(JSONArray().put(0).put(0)).put(JSONArray().put(-300).put(-300))),
            )
        return JSONObject().put("type", "excalidraw").put("version", 2).put("elements", els)
            .put("appState", JSONObject().put("viewBackgroundColor", "#fffce8")).toString().toByteArray()
    }

    private fun scenes(): List<Pair<String, ByteArray>> {
        val golden = assets.list("render/scenes").orEmpty().sorted().map { name ->
            name to assets.open("render/scenes/$name").use { it.readBytes() }
        }
        return golden + ("coded" to codedScene())
    }

    /** A view: [doc]'s export placement, scaled by [zoom]. */
    private class View(val width: Int, val height: Int, val matrix: Matrix)

    private fun viewOf(doc: ExcalidrawDocument, zoom: Float): View {
        val export = doc.exportCanvas(null)
        val m = Matrix()
        m.setTranslate(export.scrollX.toFloat(), export.scrollY.toFloat())
        m.postScale(export.scale.toFloat() * zoom, export.scale.toFloat() * zoom)
        return View(
            max(1, (export.width.toFloat() * zoom).toInt()),
            max(1, (export.height.toFloat() * zoom).toInt()),
            m,
        )
    }

    private fun render(view: View, paint: (Canvas) -> Unit): Bitmap {
        val bitmap = Bitmap.createBitmap(view.width, view.height, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        canvas.concat(view.matrix)
        paint(canvas)
        return bitmap
    }

    /** The share of pixels that differ by the conformance rule, in percent. */
    private fun diffPercent(a: Bitmap, b: Bitmap): Double {
        val w = a.width
        val h = a.height
        val pa = IntArray(w * h).also { a.getPixels(it, 0, w, 0, 0, w, h) }
        val pb = IntArray(w * h).also { b.getPixels(it, 0, w, 0, 0, w, h) }
        fun dist(p: Int, q: Int) = max(
            max(abs(Color.alpha(p) - Color.alpha(q)), abs(Color.red(p) - Color.red(q))),
            max(abs(Color.green(p) - Color.green(q)), abs(Color.blue(p) - Color.blue(q))),
        )
        fun near(p: Int, other: IntArray, x: Int, y: Int): Boolean {
            for (dy in -1..1) for (dx in -1..1) {
                val nx = x + dx
                val ny = y + dy
                if (nx in 0 until w && ny in 0 until h && dist(p, other[ny * w + nx]) <= 64) return true
            }
            return false
        }
        var count = 0
        for (y in 0 until h) for (x in 0 until w) {
            val i = y * w + x
            if (dist(pa[i], pb[i]) > 64 && (!near(pa[i], pb, x, y) || !near(pb[i], pa, x, y))) count++
        }
        return 100.0 * count / (w * h)
    }

    private var worst = 0.0
    private var worstAt = ""

    private fun assertClose(what: String, direct: Bitmap, cached: Bitmap) {
        val d = diffPercent(direct, cached)
        if (d > worst) {
            worst = d
            worstAt = what
        }
        if (d <= 0.15) return
        val name = what.replace(Regex("[^A-Za-z0-9.-]+"), "_")
        val storage = TestStorage()
        storage.openOutputFile("render-compare/bitmaps-$name-direct.png").use { direct.compress(Bitmap.CompressFormat.PNG, 100, it) }
        storage.openOutputFile("render-compare/bitmaps-$name-cached.png").use { cached.compress(Bitmap.CompressFormat.PNG, 100, it) }
        throw AssertionError("$what: the bitmap-cached drawing differs from the direct one in %.3f %% of pixels".format(d))
    }

    private fun cacheable(list: DisplayList) =
        list.items.count { i -> i.opacity > 0 && i.primitives.none { it is DrawPrimitive.Image || it is DrawPrimitive.FrameName } && i.primitives.isNotEmpty() }

    @Test
    fun bitmapsMatchDirectDrawing() {
        var made = 0
        for ((name, bytes) in scenes()) {
            val doc = ExcalidrawDocument.open(bytes)
            try {
                for (zoom in listOf(1f, 0.37f)) {
                    val view = viewOf(doc, zoom)
                    val renderer = ExcalidrawCanvasRenderer(fonts, SceneImages.fromDocument(doc))
                    val session = doc.displayListSession(false)
                    val mirror = DisplayListMirror()
                    mirror.update(session)
                    val direct = render(view) { renderer.draw(it, mirror.list) }
                    val first = render(view) { renderer.drawBitmaps(it, mirror.list, view.matrix) }
                    assertTrue("$name ×$zoom: the first draw is direct", direct.sameAs(first))
                    assertEquals("$name ×$zoom: no bitmap on first sight", 0, renderer.cachedBitmaps)
                    assertClose("$name x$zoom", direct, render(view) { renderer.drawBitmaps(it, mirror.list, view.matrix) })
                    val expected = cacheable(mirror.list)
                    assertTrue(
                        "$name ×$zoom: bitmaps for the items without images (${renderer.cachedBitmaps} of $expected)",
                        renderer.cachedBitmaps in (expected - 2)..expected,
                    )
                    made += renderer.cachedBitmaps

                    // an edit: the moved item is drawn directly, the rest from bitmaps
                    doc.moveElements(listOf(doc.elementIds().first()), 7.0, 3.0)
                    mirror.update(session)
                    val after = render(view) { renderer.draw(it, mirror.list) }
                    assertClose("$name x$zoom after an edit", after, render(view) { renderer.drawBitmaps(it, mirror.list, view.matrix) })
                    assertClose("$name x$zoom after an edit, again", after, render(view) { renderer.drawBitmaps(it, mirror.list, view.matrix) })
                    doc.moveElements(listOf(doc.elementIds().first()), -7.0, -3.0)
                    session.destroy()
                }
            } finally {
                doc.destroy()
            }
        }
        Log.i("BitmapCacheTest", "worst %.4f %% at $worstAt".format(worst))
        assertTrue("bitmaps were made", made > 0)
    }

    /** While zooming the bitmaps are scaled, not made again; after it they are made at the new scale. */
    @Test
    fun zoomingScalesBitmapsThenRemakesThem() {
        val doc = ExcalidrawDocument.open(codedScene())
        try {
            val renderer = ExcalidrawCanvasRenderer(fonts)
            val mirror = DisplayListMirror()
            mirror.update(doc.displayListSession(false))
            val at1 = viewOf(doc, 1f)
            repeat(2) { render(at1) { renderer.drawBitmaps(it, mirror.list, at1.matrix) } }
            val bitmaps = renderer.cachedBitmaps
            assertEquals(cacheable(mirror.list), bitmaps)
            val pixels = renderer.bitmapPixels
            val at2 = viewOf(doc, 1.6f)
            val direct2 = render(at2) { renderer.draw(it, mirror.list) }
            // scaled: blurrier, but every item is still there
            val zooming = render(at2) { renderer.drawBitmaps(it, mirror.list, at2.matrix, zooming = true) }
            assertEquals(bitmaps, renderer.cachedBitmaps)
            assertTrue("scaled bitmaps are close", diffPercent(direct2, zooming) < 5.0)
            // the zoom ended: made again at 1.6
            assertClose("after the zoom", direct2, render(at2) { renderer.drawBitmaps(it, mirror.list, at2.matrix) })
            assertEquals(bitmaps, renderer.cachedBitmaps)
        } finally {
            doc.destroy()
        }
    }

    /** Beyond the budget, items are drawn directly. */
    @Test
    fun overBudgetItemsAreDrawnDirectly() {
        val doc = ExcalidrawDocument.open(codedScene())
        try {
            val renderer = ExcalidrawCanvasRenderer(fonts)
            renderer.maxBitmapPixels = 0
            val mirror = DisplayListMirror()
            mirror.update(doc.displayListSession(false))
            val view = viewOf(doc, 1f)
            val direct = render(view) { renderer.draw(it, mirror.list) }
            repeat(2) {
                assertTrue(direct.sameAs(render(view) { renderer.drawBitmaps(it, mirror.list, view.matrix) }))
            }
            assertEquals(0, renderer.cachedBitmaps)
        } finally {
            doc.destroy()
        }
    }
}
