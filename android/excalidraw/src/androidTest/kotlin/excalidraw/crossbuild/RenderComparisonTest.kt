package excalidraw.crossbuild

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Color
import android.os.Build
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.services.storage.TestStorage
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import uniffi.excalidraw_crossbuild_ffi.TextMeasurer
import kotlin.math.abs
import kotlin.math.max

/**
 * Conformance with upstream Excalidraw on Android, measured as the web
 * conformance page (web/apps/demo/src/conformance.ts) measures it in each
 * browser. For every step of golden/cases/render-*.json the page compares
 * (named `case step`):
 *
 * 1. our `exportCanvas(config)` for the step's export config, painted with
 *    [ExcalidrawCanvasRenderer] by [ExcalidrawPngExport.render], against
 *    headless Chromium's rasterization of upstream's own SVG from
 *    golden/expected/ (Android can't rasterize SVG; made on the host by
 *    :jvm-tests:renderReferences with the page's whole-pixel size and
 *    inlined bundled fonts), pixel by pixel;
 * 2. our `exportSvg(config)`, run here, with upstream's SVG, as text, apart
 *    from the embedded scene's zlib bytes and upstream's test-mode `data-id`s.
 *
 * A pixel differs when some channel differs by more than [THRESHOLD] from
 * every pixel of the other image within [RADIUS] px (either way round),
 * which absorbs anti-aliasing and sub-pixel offsets. Only the SVG's whole
 * pixels are compared. A step passes when at most [MAX_DIFF_PERCENT] % of its
 * pixels differ.
 *
 * Writes render-compare/<case>-<step>-{actual,expected,diff}.png,
 * conformance.json (the shape scripts/conformance-report.mjs reads) and
 * summary.txt through TestStorage (copied to android/build/render-compare/).
 */
@RunWith(AndroidJUnit4::class)
class RenderComparisonTest {
    companion object {
        const val THRESHOLD = 64
        const val RADIUS = 1
        const val MAX_DIFF_PERCENT = 0.15

        private const val FRAME_NAMES = "frame names: the SVG export draws them, the canvas (as upstream's) does not"

        /**
         * Differences we know of, by `case step`, that are not the renderer's.
         * They are compared and reported but do not fail the test. The frame
         * names are the web page's KNOWN entries, with the same keys.
         */
        val KNOWN = mapOf(
            "render-frames 0" to FRAME_NAMES,
            "render-frames 2" to "frame names (see render-frames 0)",
            "render-embed-scene 0" to "frame name (see render-frames 0)",
            // Seen in the diff: the frame outline's edge alpha (no background,
            // so Skia's and Chromium's anti-aliasing differ in alpha), and the
            // "✓ 😀" glyphs, from system fallback fonts that differ between
            // Android and Chromium (step 0 shows them too, under the limit).
            "render-embed-scene 1" to "transparent background: edge alpha differs between Skia and Chromium; " +
                "the ✓ and emoji come from Android's system fallback fonts",
        )
    }

    /** Upstream's test-mode metrics, which the golden cases were made with: 10px per UTF-16 unit. */
    private object Mono : TextMeasurer {
        override fun lineWidth(text: String, font: String): Double = text.length * 10.0
    }

    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val assets = instrumentation.context.assets
    private val storage = TestStorage()

    private fun asset(path: String): ByteArray = assets.open(path).use { it.readBytes() }

    @Test
    fun goldenRenderStepsMatchUpstream() {
        val manifestText = runCatching { String(asset("render/manifest.json")) }.getOrNull()
        assumeTrue("no render references: run ./gradlew :jvm-tests:renderReferences", manifestText != null)
        val manifest = JSONArray(manifestText)
        val fonts = ExcalidrawFonts(instrumentation.targetContext.cacheDir)
        val steps = JSONArray()
        val failures = mutableListOf<String>()
        val svgDiffs = mutableListOf<String>()
        val summary = StringBuilder()
        for (i in 0 until manifest.length()) {
            val m = manifest.getJSONObject(i)
            val name = m.getString("name")
            val step = m.getInt("step")
            val key = "$name $step"
            val file = "$name-$step"
            val config = if (m.isNull("config")) null else m.getString("config")
            val upstreamSvg = String(asset("render/upstream/$file.svg"))
            val expected = assets.open("render/expected/$file.png").use { BitmapFactory.decodeStream(it) }

            val doc = ExcalidrawDocument.open(asset("render/scenes/${m.getString("scene")}"), Mono)
            val (actual, svgDiff) = try {
                // upstream's expected SVGs are generated without inlined fonts
                // (golden/generate.test.ts `skipInliningFonts: true`)
                val svgConfig = JSONObject(config ?: "{}").put("skipInliningFonts", true).toString()
                val svgDiff = firstDifference(body(doc.exportSvg(svgConfig)), body(upstreamSvg))
                val layout = doc.exportCanvas(config)
                val renderer = ExcalidrawCanvasRenderer(fonts, SceneImages.fromDocument(doc))
                ExcalidrawPngExport.render(layout, renderer) to svgDiff
            } finally {
                doc.destroy()
            }
            assertEquals("$key: exportCanvas width on the host and here", expected.width, actual.width)
            assertEquals("$key: exportCanvas height on the host and here", expected.height, actual.height)

            val (diffPixels, diff) = compare(actual, expected, m.getInt("compareWidth"), m.getInt("compareHeight"))
            val percent = 100.0 * diffPixels / (actual.width * actual.height)
            val pass = percent <= MAX_DIFF_PERCENT
            val known = KNOWN[key]
            if (!pass && known == null) failures += "$key: %.3f %%".format(percent)
            if (svgDiff != null) svgDiffs += "$key: $svgDiff"
            save("$file-actual.png", actual)
            save("$file-expected.png", expected)
            save("$file-diff.png", diff)
            steps.put(
                JSONObject().put("name", name).put("step", step).put("config", config ?: JSONObject.NULL)
                    .put("width", actual.width).put("height", actual.height)
                    .put("diffPixels", diffPixels).put("diffPercent", percent).put("pass", pass)
                    .put("known", known ?: JSONObject.NULL).put("svgIdentical", svgDiff == null)
                    .put("svgDiff", svgDiff ?: JSONObject.NULL),
            )
            val verdict = if (pass) "ok" else if (known != null) "KNOWN: $known" else "MISMATCH"
            val line = String.format(
                "%-28s svg %s %5dx%-5d %8d px  %7.3f %%  %s",
                key, if (svgDiff == null) "identical" else "DIFFERS  ", actual.width, actual.height, diffPixels, percent, verdict,
            )
            summary.append(line).append('\n')
            Log.i("ExcalidrawRender", line)
        }
        val report = JSONObject()
            .put("platform", "android")
            .put("environment", "${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT}), ${Build.SUPPORTED_ABIS.firstOrNull()}")
            .put("threshold", THRESHOLD).put("radius", RADIUS).put("maxDiffPercent", MAX_DIFF_PERCENT)
            .put("steps", steps)
        storage.openOutputFile("render-compare/conformance.json").use { it.write(report.toString(2).toByteArray()) }
        storage.openOutputFile("render-compare/summary.txt").use { it.write(summary.toString().toByteArray()) }
        println(summary)
        assertTrue("no steps compared", steps.length() > 30)
        assertTrue("exportSvg differs from upstream's:\n${svgDiffs.joinToString("\n")}", svgDiffs.isEmpty())
        assertTrue("steps differing from upstream's SVG: $failures\n$summary", failures.isEmpty())
    }

    private fun save(name: String, bmp: Bitmap) {
        storage.openOutputFile("render-compare/$name").use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
    }

    /** The SVG without the parts we don't compare (conformance.ts `body`). */
    private fun body(svg: String): String = svg
        .replaceFirst(Regex("<metadata>[\\s\\S]*?</metadata>"), "<metadata></metadata>")
        .replace(Regex(" data-id=\"[^\"]*\""), "")

    private fun firstDifference(a: String, b: String): String? {
        if (a == b) return null
        var i = 0
        while (i < a.length && i < b.length && a[i] == b[i]) i++
        fun around(s: String) = s.substring(max(0, i - 40), minOf(s.length, i + 60))
        return "at $i: ours …${around(a)}… upstream …${around(b)}…"
    }

    /**
     * Count of differing pixels within the first `cw` × `ch` pixels, and a
     * diff image (red: differs; gray: the reference over white), as
     * conformance.ts `compare`.
     */
    private fun compare(a: Bitmap, b: Bitmap, cw: Int, ch: Int): Pair<Int, Bitmap> {
        val w = a.width
        val h = a.height
        val pa = IntArray(w * h).also { a.getPixels(it, 0, w, 0, 0, w, h) }
        val pb = IntArray(w * h).also { b.getPixels(it, 0, w, 0, 0, w, h) }
        val out = IntArray(w * h)
        var count = 0
        for (y in 0 until h) for (x in 0 until w) {
            val i = y * w + x
            val bad = x < cw && y < ch && dist(pa[i], pb[i]) > THRESHOLD &&
                (!near(pa[i], pb, x, y, w, h) || !near(pb[i], pa, x, y, w, h))
            if (bad) {
                count++
                out[i] = Color.rgb(255, 0, 0)
            } else {
                val alpha = Color.alpha(pb[i]) / 255.0
                val g = (255 - (255 - luma(pb[i]) * alpha - 255 * (1 - alpha)) / 4).toInt()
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

    private fun luma(p: Int) = (Color.red(p) * 299 + Color.green(p) * 587 + Color.blue(p) * 114) / 1000.0
}
