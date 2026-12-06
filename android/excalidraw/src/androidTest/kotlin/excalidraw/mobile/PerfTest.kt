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
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_ffi.Bounds
import uniffi.excalidraw_ffi.DrawPrimitive
import uniffi.excalidraw_ffi.ExcalidrawDocument
import uniffi.excalidraw_ffi.PointerKind
import uniffi.excalidraw_ffi.PointerModifiers
import kotlin.math.cos
import kotlin.math.sin

/**
 * Timing of the operations an app does per frame or per gesture on a large
 * scene (~2,000 mixed elements with text and freedraw). Reports medians of
 * [RUNS] runs after a warm-up (the drag steps: medians over every step of
 * those runs); writes render-compare/perf.json and perf.txt.
 *
 * Two drags of e10: one viewed at zoom 1 through a 2048 px window (where
 * viewport culling keeps the list short), and one with the whole scene in
 * view, through a [DisplayListMirror] and [ExcalidrawCanvasRenderer.drawCached],
 * compared with the whole `displayList` drawn directly.
 */
@RunWith(AndroidJUnit4::class)
class PerfTest {
    companion object {
        const val RUNS = 5
        const val COUNT = 2000
        const val DRAG_STEPS = 30
        const val DRAG_STEP_PX = 3.0
        val NO_MODIFIERS = PointerModifiers(shift = false, ctrlOrCmd = false, alt = false)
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
        var viewportItems = 0
        val zoomedOutChanged = mutableListOf<Int>()
        var zoomedOutItems = 0
        var pictures = 0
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
            // the same 2048 px window, but listing only what intersects it
            lateinit var vpList: uniffi.excalidraw_ffi.DisplayList
            val tListVp = time { vpList = doc.displayList(false, Bounds(0.0, 0.0, 2048.0, 2048.0)) }
            val tRenderVp = time {
                canvas.save()
                renderer.draw(canvas, vpList)
                canvas.restore()
            }
            viewportItems = vpList.items.size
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
                rec("displayList 1:1 viewport", tListVp); rec("render 1:1 viewport list", tRenderVp)
            }

            // A selection-tool drag of e10, as web/apps/demo/src/perf-page.ts
            // runs it: per pointer event, pointerMove, then the display list of
            // a 2048x2048 window centred on the pointer, drawn at zoom 1.
            val e10 = JSONObject(doc.elementJson("e10")!!)
            val x0 = e10.getDouble("x")
            var px = x0 + e10.getDouble("width") / 2
            val py = e10.getDouble("y") + e10.getDouble("height") / 2
            // e10 has a transparent background: select it so that a press inside drags it
            doc.select(listOf("e10"), false)
            doc.pointerDown(px, py, PointerKind.MOUSE, NO_MODIFIERS, 0.5)
            repeat(DRAG_STEPS) {
                px += DRAG_STEP_PX
                val tStepMove = time { doc.pointerMove(px, py, NO_MODIFIERS, 0.5) }
                val vp = Bounds(px - 1024.0, py - 1024.0, px + 1024.0, py + 1024.0)
                val tStepList = time { vpList = doc.displayList(false, vp) }
                val tStepDraw = time {
                    canvas.save()
                    canvas.translate(-vp.x1.toFloat(), -vp.y1.toFloat())
                    renderer.draw(canvas, vpList)
                    canvas.restore()
                }
                if (run > 0) {
                    rec("drag step: pointerMove", tStepMove); rec("drag step: displayList (viewport)", tStepList)
                    rec("drag step: draw (viewport)", tStepDraw); rec("drag step: total", tStepMove + tStepList + tStepDraw)
                }
            }
            doc.pointerUp(px, py, NO_MODIFIERS)
            val moved = JSONObject(doc.elementJson("e10")!!).getDouble("x") - x0
            assertEquals(DRAG_STEPS * DRAG_STEP_PX, moved, 1e-9)

            // The same drag with the whole scene in view, drawn as "render
            // whole scene 2048px": culling leaves every item in the list, so
            // this is where the session (only the changed items cross the
            // FFI) and the picture cache (unchanged items replayed) count.
            // "session.update" includes DisplayListMirror.apply. It runs
            // before the comparison's displayList, so it is the one that
            // regenerates the dragged element's shape.
            val session = doc.displayListSession(false)
            val mirror = DisplayListMirror()
            val cached = ExcalidrawCanvasRenderer(fonts)
            fun drawWhole(draw: () -> Unit) {
                canvas.save()
                canvas.scale(2048f / 8000f, 2048f / 8000f)
                draw()
                canvas.restore()
            }
            val tReset = time { mirror.update(session) }
            val tFirstDraw = time { drawWhole { cached.drawCached(canvas, mirror.list) } }
            val tRecord = time { drawWhole { cached.drawCached(canvas, mirror.list) } }
            if (run > 0) {
                rec("zoomed-out: session.update (reset)", tReset)
                rec("zoomed-out: first draw (cached path)", tFirstDraw)
                rec("zoomed-out: second draw (records pictures)", tRecord)
            }
            val x1 = JSONObject(doc.elementJson("e10")!!).getDouble("x")
            px = x1 + e10.getDouble("width") / 2
            doc.select(listOf("e10"), false)
            doc.pointerDown(px, py, PointerKind.MOUSE, NO_MODIFIERS, 0.5)
            repeat(DRAG_STEPS) {
                px += DRAG_STEP_PX
                val tStepMove = time { doc.pointerMove(px, py, NO_MODIFIERS, 0.5) }
                lateinit var delta: uniffi.excalidraw_ffi.DisplayListDelta
                val tStepUpdate = time {
                    delta = session.update()
                    mirror.apply(delta)
                }
                val tStepDraw = time { drawWhole { cached.drawCached(canvas, mirror.list) } }
                val tStepWhole = time { list = doc.displayList(false) }
                val tStepDrawDirect = time { drawWhole { renderer.draw(canvas, list) } }
                if (run > 0) {
                    zoomedOutChanged += delta.changed.size
                    zoomedOutItems = delta.order.size
                    rec("zoomed-out drag: pointerMove", tStepMove)
                    rec("zoomed-out drag: session.update", tStepUpdate)
                    rec("zoomed-out drag: draw (picture cache)", tStepDraw)
                    rec("zoomed-out drag: total", tStepMove + tStepUpdate + tStepDraw)
                    rec("zoomed-out drag: displayList (whole)", tStepWhole)
                    rec("zoomed-out drag: draw (no cache)", tStepDrawDirect)
                    rec("zoomed-out drag: total (no session, no cache)", tStepMove + tStepWhole + tStepDrawDirect)
                }
            }
            doc.pointerUp(px, py, NO_MODIFIERS)
            assertEquals(DRAG_STEPS * DRAG_STEP_PX, JSONObject(doc.elementJson("e10")!!).getDouble("x") - x1, 1e-9)
            pictures = cached.cachedPictures
            session.destroy()
            doc.destroy()
        }
        val out = JSONObject().put("elements", COUNT).put("bytes", bytes.size).put("displayItems", items)
            .put("primitives", primitives).put("pathCommands", commands).put("viewportItems", viewportItems)
            .put("dragSteps", DRAG_STEPS * RUNS).put("device", android.os.Build.MODEL)
            .put("abi", android.os.Build.SUPPORTED_ABIS.first())
            .put("zoomedOutItems", zoomedOutItems).put("zoomedOutPictures", pictures)
            .put("zoomedOutChangedMedian", median(zoomedOutChanged.map { it.toDouble() }).toInt())
            .put("zoomedOutChangedMax", zoomedOutChanged.max())
        val sb = StringBuilder("large scene: $COUNT elements, ${bytes.size / 1024} KiB JSON, $items items, $primitives primitives, $commands path commands, $viewportItems items in the 1:1 viewport list\n")
        sb.append(
            "zoomed-out drag: $zoomedOutItems items in view, changed items per session.update: " +
                "median ${median(zoomedOutChanged.map { it.toDouble() }).toInt()}, min ${zoomedOutChanged.min()}, " +
                "max ${zoomedOutChanged.max()} (over ${zoomedOutChanged.size} steps); $pictures pictures cached\n",
        )
        for ((k, v) in results) {
            out.put(k, JSONObject().put("medianMs", median(v)).put("minMs", v.min()).put("maxMs", v.max()))
            sb.append(String.format("%-46s median %8.1f ms  (min %.1f, max %.1f)\n", k, median(v), v.min(), v.max()))
        }
        Log.i("ExcalidrawPerf", sb.toString())
        println(sb)
        TestStorage().openOutputFile("render-compare/perf.json").use { it.write(out.toString(2).toByteArray()) }
        TestStorage().openOutputFile("render-compare/perf.txt").use { it.write(sb.toString().toByteArray()) }
    }
}
