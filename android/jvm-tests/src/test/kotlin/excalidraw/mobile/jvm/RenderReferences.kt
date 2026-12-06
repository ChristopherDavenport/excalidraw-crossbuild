package excalidraw.mobile.jvm

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonObject
import uniffi.excalidraw_ffi.DisplayList
import uniffi.excalidraw_ffi.DrawPrimitive
import uniffi.excalidraw_ffi.ExcalidrawDocument
import uniffi.excalidraw_ffi.PathCommand
import java.io.File
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.floor
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sin

/** Scenes rendered in dark mode as well. */
private val DARK = setOf("render-basic", "render-fills", "render-sticky-notes", "render-text", "render-frames", "render-images")

/**
 * For each golden/cases/render-*.json: writes the input scene, the viewport
 * both sides render (scene rectangle + scale), and the scene's exportSvg
 * output for exactly that viewport (`x`, `y`, `width`, `height`, padding 0).
 *
 * Usage: RenderReferencesKt <golden/cases> <outDir>
 */
fun main(args: Array<String>) {
    val cases = File(args[0])
    val out = File(args[1])
    File(out, "scenes").mkdirs()
    File(out, "svg").mkdirs()
    val manifest = mutableListOf<JsonObject>()
    for (file in cases.listFiles()!!.filter { it.name.startsWith("render-") }.sortedBy { it.name }) {
        val name = file.nameWithoutExtension
        val input = Json.parseToJsonElement(file.readText()).jsonObject.getValue("input").toString()
        File(out, "scenes/$name.excalidraw").writeText(input)
        val doc = ExcalidrawDocument.open(input.toByteArray())
        val b = bounds(doc.displayList(false))
        val margin = 16.0
        val x = floor(b[0] - margin)
        val y = floor(b[1] - margin)
        val w = ceil(b[2] + margin) - x
        val h = ceil(b[3] + margin) - y
        val scale = if (w * h * 4 > 4_000_000) 1.0 else 2.0
        for (dark in listOf(false, true)) {
            if (dark && name !in DARK) continue
            val variant = if (dark) "$name-dark" else name
            val config = """{"x":$x,"y":$y,"width":$w,"height":$h,"padding":0,"scale":$scale""" +
                (if (dark) ""","theme":"dark"""" else "") + "}"
            File(out, "svg/$variant.svg").writeText(doc.exportSvg(config))
            manifest += JsonObject(
                mapOf(
                    "name" to JsonPrimitive(variant),
                    "scene" to JsonPrimitive("$name.excalidraw"),
                    "x" to JsonPrimitive(x), "y" to JsonPrimitive(y),
                    "width" to JsonPrimitive(w), "height" to JsonPrimitive(h),
                    "scale" to JsonPrimitive(scale),
                    "dark" to JsonPrimitive(dark),
                ),
            )
            println("$variant: viewport $x,$y ${w}x$h @${scale}x")
        }
    }
    File(out, "manifest.json").writeText(JsonArray(manifest).toString())
}

/** Scene-space bounds [minX, minY, maxX, maxY] of what a display list paints. */
private fun bounds(list: DisplayList): DoubleArray {
    var minX = Double.POSITIVE_INFINITY
    var minY = Double.POSITIVE_INFINITY
    var maxX = Double.NEGATIVE_INFINITY
    var maxY = Double.NEGATIVE_INFINITY
    for (item in list.items) {
        val t = item.transform
        val c = cos(t.angle)
        val s = sin(t.angle)
        fun add(px: Double, py: Double) {
            val dx = px - t.cx
            val dy = py - t.cy
            val sx = t.x + t.cx + dx * c - dy * s
            val sy = t.y + t.cy + dx * s + dy * c
            minX = min(minX, sx); maxX = max(maxX, sx)
            minY = min(minY, sy); maxY = max(maxY, sy)
        }
        for (p in item.primitives) when (p) {
            is DrawPrimitive.Path -> for (cmd in p.commands) when (cmd) {
                is PathCommand.MoveTo -> add(cmd.x, cmd.y)
                is PathCommand.LineTo -> add(cmd.x, cmd.y)
                is PathCommand.CubicTo -> { add(cmd.x1, cmd.y1); add(cmd.x2, cmd.y2); add(cmd.x, cmd.y) }
                is PathCommand.QuadTo -> { add(cmd.x1, cmd.y1); add(cmd.x, cmd.y) }
                PathCommand.Close -> {}
            }
            is DrawPrimitive.Text -> {
                val w = p.text.length * p.fontSize * 0.7
                add(p.x - w, p.y - p.fontSize * 1.2)
                add(p.x + w, p.y + p.fontSize * 0.5)
            }
            is DrawPrimitive.Image -> { add(p.x, p.y); add(p.x + p.width, p.y + p.height) }
        }
    }
    return doubleArrayOf(minX, minY, maxX, maxY)
}
