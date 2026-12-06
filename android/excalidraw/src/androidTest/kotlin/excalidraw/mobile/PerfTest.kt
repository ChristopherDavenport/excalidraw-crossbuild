package excalidraw.mobile

import android.graphics.Bitmap
import android.graphics.Canvas
import android.os.SystemClock
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.services.storage.TestStorage
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_ffi.DrawPrimitive
import uniffi.excalidraw_ffi.ExcalidrawDocument
import kotlin.math.cos
import kotlin.math.sin

/**
 * Timing of the operations an app does per frame or per gesture on a large
 * scene (~2,000 mixed elements with text and freedraw). Reports medians of
 * [RUNS] runs after a warm-up; writes render-compare/perf.json.
 */
@RunWith(AndroidJUnit4::class)
class PerfTest {
    companion object {
        const val RUNS = 5
        const val COUNT = 2000
    }

    /** A deterministic scene of [n] elements laid out in a grid. */
    private fun bigScene(n: Int): String {
        val rnd = java.util.Random(42)
        val els = JSONArray()
        val types = listOf("rectangle", "ellipse", "diamond", "text", "freedraw", "arrow", "line", "rectangle", "text", "ellipse")
        val fills = listOf("hachure", "cross-hatch", "solid", "zigzag")
        for (i in 0 until n) {
            val type = types[i % types.size]
            val x = (i % 50) * 160.0
            val y = (i / 50) * 120.0
            val e = JSONObject()
                .put("id", "e$i").put("type", type).put("x", x).put("y", y)
                .put("width", 120).put("height", 80).put("angle", if (i % 13 == 0) 0.3 else 0)
                .put("strokeColor", "#1e1e1e").put("backgroundColor", if (i % 3 == 0) "#a5d8ff" else "transparent")
                .put("fillStyle", fills[i % fills.size]).put("strokeWidth", 1 + i % 3)
                .put("strokeStyle", if (i % 7 == 0) "dashed" else "solid").put("roughness", i % 3)
                .put("opacity", 100).put("seed", 1000 + i).put("version", 1).put("versionNonce", i)
                .put("isDeleted", false).put("groupIds", JSONArray()).put("boundElements", JSONArray())
                .put("roundness", if (i % 4 == 0) JSONObject().put("type", 3) else JSONObject.NULL)
            when (type) {
                "text" -> e.put("text", "Label $i\nsecond line").put("fontSize", 20).put("fontFamily", 5)
                    .put("textAlign", "left").put("verticalAlign", "top").put("originalText", "Label $i\nsecond line")
                    .put("lineHeight", 1.25).put("autoResize", true).put("containerId", JSONObject.NULL)
                "freedraw" -> {
                    val pts = JSONArray()
                    var px = 0.0
                    var py = 0.0
                    for (k in 0 until 60) {
                        pts.put(JSONArray().put(px).put(py))
                        px += 2 + rnd.nextDouble() * 2
                        py += sin(k / 5.0) * 4
                    }
                    e.put("points", pts).put("pressures", JSONArray()).put("simulatePressure", true)
                }
                "arrow", "line" -> e.put(
                    "points",
                    JSONArray().put(JSONArray().put(0).put(0)).put(JSONArray().put(60).put(cos(i.toDouble()) * 40))
                        .put(JSONArray().put(120).put(80)),
                ).put("endArrowhead", if (type == "arrow") "arrow" else JSONObject.NULL)
                    .put("startArrowhead", JSONObject.NULL).put("startBinding", JSONObject.NULL).put("endBinding", JSONObject.NULL)
            }
            els.put(e)
        }
        return JSONObject().put("type", "excalidraw").put("version", 2).put("source", "perf")
            .put("elements", els).put("appState", JSONObject().put("viewBackgroundColor", "#ffffff"))
            .put("files", JSONObject()).toString()
    }

    private inline fun time(block: () -> Unit): Double {
        val t = SystemClock.elapsedRealtimeNanos()
        block()
        return (SystemClock.elapsedRealtimeNanos() - t) / 1e6
    }

    private fun median(v: List<Double>) = v.sorted()[v.size / 2]

    @Test
    fun largeScene() {
        val ctx = InstrumentationRegistry.getInstrumentation().targetContext
        val bytes = bigScene(COUNT).toByteArray()
        val fonts = ExcalidrawFonts(ctx.cacheDir)
        val renderer = ExcalidrawCanvasRenderer(fonts)
        val bmp = Bitmap.createBitmap(2048, 2048, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bmp)
        val results = linkedMapOf<String, MutableList<Double>>()
        fun rec(k: String, ms: Double) { results.getOrPut(k) { mutableListOf() } += ms }
        var items = 0
        var primitives = 0
        var commands = 0
        repeat(RUNS + 1) { run ->
            lateinit var doc: ExcalidrawDocument
            val tOpen = time { doc = ExcalidrawDocument.open(bytes) }
            lateinit var list: uniffi.excalidraw_ffi.DisplayList
            val tList = time { list = doc.displayList(false) }
            val tList2 = time { list = doc.displayList(false) }
            val tRender = time {
                canvas.save()
                canvas.scale(2048f / 8000f, 2048f / 8000f)
                renderer.draw(canvas, list)
                canvas.restore()
            }
            val tRender1to1 = time {
                // 1:1 zoom on the top-left part of the scene (what a phone shows)
                canvas.save()
                renderer.draw(canvas, list)
                canvas.restore()
            }
            val tMove = time { doc.moveElements(listOf("e10"), 5.0, 5.0) }
            val tMoveList = time { list = doc.displayList(false) }
            val tSave = time { doc.toJson(false) }
            // the same shapes generated in Rust but returned as one string:
            // compare with displayList to see the cost of lowering the list
            val tSvg = time { doc.exportSvg() }
            items = list.items.size
            primitives = list.items.sumOf { it.primitives.size }
            commands = list.items.sumOf { i -> i.primitives.sumOf { p -> if (p is DrawPrimitive.Path) p.commands.size else 0 } }
            if (run > 0) {
                rec("open", tOpen); rec("displayList (first)", tList); rec("displayList (again)", tList2)
                rec("render whole scene 2048px", tRender); rec("render 1:1 (2048px window)", tRender1to1)
                rec("moveElements(1)", tMove); rec("displayList after move", tMoveList); rec("toJson", tSave); rec("exportSvg (for comparison)", tSvg)
            }
            doc.destroy()
        }
        val out = JSONObject().put("elements", COUNT).put("bytes", bytes.size).put("displayItems", items)
            .put("primitives", primitives).put("pathCommands", commands).put("device", android.os.Build.MODEL)
            .put("abi", android.os.Build.SUPPORTED_ABIS.first())
        val sb = StringBuilder("large scene: $COUNT elements, ${bytes.size / 1024} KiB JSON, $items items, $primitives primitives, $commands path commands\n")
        for ((k, v) in results) {
            out.put(k, JSONObject().put("medianMs", median(v)).put("minMs", v.min()).put("maxMs", v.max()))
            sb.append(String.format("%-30s median %8.1f ms  (min %.1f, max %.1f)\n", k, median(v), v.min(), v.max()))
        }
        Log.i("ExcalidrawPerf", sb.toString())
        println(sb)
        TestStorage().openOutputFile("render-compare/perf.json").use { it.write(out.toString(2).toByteArray()) }
        TestStorage().openOutputFile("render-compare/perf.txt").use { it.write(sb.toString().toByteArray()) }
    }
}
