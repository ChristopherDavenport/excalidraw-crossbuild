package excalidraw.mobile

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.services.storage.TestStorage
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_ffi.ExcalidrawDocument
import kotlin.math.abs
import kotlin.math.max

/**
 * Renders the scenes of golden/cases/render-*.json with
 * [ExcalidrawCanvasRenderer] and compares them with headless Chromium's
 * rendering of the same scene's exportSvg (made by :jvm-tests:renderReferences,
 * same viewport, scale and background).
 *
 * A pixel differs when some channel differs by more than [THRESHOLD] from the
 * reference pixel and from every reference pixel within [RADIUS] px (and
 * vice versa), which absorbs anti-aliasing and sub-pixel offsets. A scene
 * passes when at most [MAX_DIFF_PERCENT] % of its pixels differ.
 *
 * Writes render-compare/<scene>-{actual,expected,diff}.png and report.json
 * through TestStorage (copied to android/build/render-compare/).
 */
@RunWith(AndroidJUnit4::class)
class RenderComparisonTest {
    companion object {
        const val THRESHOLD = 64
        const val RADIUS = 1
        const val MAX_DIFF_PERCENT = 0.15

        /**
         * Scenes whose difference is understood and not the renderer's to fix.
         * They are compared and reported but do not fail the test.
         */
        val KNOWN = mapOf(
            "render-frames" to "frame names: exportSvg draws them, the display list (like upstream's canvas, where App.tsx renders them as DOM) does not",
            "render-frames-dark" to "frame names (see render-frames)",
            "render-embed-scene" to "frame name (see render-frames); emoji drawn by the system emoji font",
            "render-images" to "SVG image file (Android has no SVG decoder); frame name (see render-frames)",
            "render-images-dark" to "SVG image file; frame name (see render-frames)",
        )
    }

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val assets = instrumentation.context.assets
    private val storage = TestStorage()

    @Test
    fun scenesMatchChromiumExport() {
        val manifestText = runCatching { assets.open("render/manifest.json").use { String(it.readBytes()) } }.getOrNull()
        assumeTrue("no render references: run ./gradlew :jvm-tests:renderReferences", manifestText != null)
        val manifest = JSONArray(manifestText)
        val fonts = ExcalidrawFonts(instrumentation.targetContext.cacheDir)
        val report = JSONArray()
        val failures = mutableListOf<String>()
        val summary = StringBuilder()
        for (i in 0 until manifest.length()) {
            val m = manifest.getJSONObject(i)
            val name = m.getString("name")
            val sceneBytes = assets.open("render/scenes/${m.getString("scene")}").use { it.readBytes() }
            val expected = assets.open("render/expected/$name.png").use { BitmapFactory.decodeStream(it) }
            val scale = m.getDouble("scale").toFloat()

            val doc = ExcalidrawDocument.open(sceneBytes)
            val list = doc.displayList(m.getBoolean("dark"))
            val renderer = ExcalidrawCanvasRenderer(fonts, SceneImages.fromSceneJson(doc.toJson(false)))
            val actual = Bitmap.createBitmap(expected.width, expected.height, Bitmap.Config.ARGB_8888)
            val canvas = Canvas(actual)
            canvas.scale(scale, scale)
            canvas.translate(-m.getDouble("x").toFloat(), -m.getDouble("y").toFloat())
            renderer.draw(canvas, list)

            val (diffPixels, diff) = compare(actual, expected)
            val percent = 100.0 * diffPixels / (actual.width * actual.height)
            val pass = percent <= MAX_DIFF_PERCENT
            val known = KNOWN[name]
            if (!pass && known == null) failures += name
            save("$name-actual.png", actual)
            save("$name-expected.png", expected)
            save("$name-diff.png", diff)
            report.put(
                JSONObject().put("name", name).put("width", actual.width).put("height", actual.height)
                    .put("diffPixels", diffPixels).put("diffPercent", percent).put("pass", pass).put("known", known ?: JSONObject.NULL),
            )
            val line = String.format("%-28s %5dx%-5d %8d px  %7.3f %%  %s", name, actual.width, actual.height, diffPixels, percent, if (pass) "ok" else if (known != null) "KNOWN: $known" else "MISMATCH")
            summary.append(line).append('\n')
            Log.i("ExcalidrawRender", line)
        }
        storage.openOutputFile("render-compare/report.json").use { it.write(report.toString(2).toByteArray()) }
        storage.openOutputFile("render-compare/summary.txt").use { it.write(summary.toString().toByteArray()) }
        println(summary)
        assertTrue("scenes differing from the Chromium reference: $failures\n$summary", failures.isEmpty())
    }

    private fun save(name: String, bmp: Bitmap) {
        storage.openOutputFile("render-compare/$name").use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    /** Count of differing pixels, and a diff image (red: differs, gray: reference). */
    private fun compare(a: Bitmap, b: Bitmap): Pair<Int, Bitmap> {
        val w = a.width
        val h = a.height
        val pa = IntArray(w * h).also { a.getPixels(it, 0, w, 0, 0, w, h) }
        val pb = IntArray(w * h).also { b.getPixels(it, 0, w, 0, 0, w, h) }
        val out = IntArray(w * h)
        var count = 0
        for (y in 0 until h) for (x in 0 until w) {
            val i = y * w + x
            val bad = dist(pa[i], pb[i]) > THRESHOLD &&
                (!near(pa[i], pb, x, y, w, h) || !near(pb[i], pa, x, y, w, h))
            if (bad) {
                count++
                out[i] = Color.rgb(255, 0, 0)
            } else {
                val g = 255 - (255 - luma(pb[i])) / 4
                out[i] = Color.rgb(g, g, g)
            }
        }
        return count to Bitmap.createBitmap(out, w, h, Bitmap.Config.ARGB_8888)
    }

    private fun near(p: Int, other: IntArray, x: Int, y: Int, w: Int, h: Int): Boolean {
        for (dy in -RADIUS..RADIUS) for (dx in -RADIUS..RADIUS) {
            val nx = x + dx
            val ny = y + dy
            if (nx in 0 until w && ny in 0 until h && dist(p, other[ny * w + nx]) <= THRESHOLD) return true
        }
        return false
    }

    private fun dist(p: Int, q: Int): Int = max(
        max(abs(Color.alpha(p) - Color.alpha(q)), abs(Color.red(p) - Color.red(q))),
        max(abs(Color.green(p) - Color.green(q)), abs(Color.blue(p) - Color.blue(q))),
    )

    private fun luma(p: Int) = (Color.red(p) * 299 + Color.green(p) * 587 + Color.blue(p) * 114) / 1000
}
