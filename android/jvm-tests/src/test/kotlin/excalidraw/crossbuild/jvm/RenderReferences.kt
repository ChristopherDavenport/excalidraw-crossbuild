package excalidraw.crossbuild.jvm

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import uniffi.excalidraw_crossbuild_ffi.TextMeasurer
import uniffi.excalidraw_crossbuild_ffi.bundledFonts
import java.io.File
import java.util.Base64
import kotlin.math.floor

/**
 * Inputs of the on-device render comparison (RenderComparisonTest), the
 * Android counterpart of web/apps/demo/src/conformance.ts: for every step of
 * golden/cases/render-*.json that the web page compares (the same steps,
 * named `case step`), writes
 *
 * - `scenes/<case>.excalidraw`: the case's input scene;
 * - `upstream/<case>-<step>.svg`: upstream's own SVG for the step, from
 *   golden/expected/, as it is;
 * - `manifest.json`: per step its export config, the size of our
 *   `exportCanvas` for it (the size upstream's SVG is rasterized at) and the
 *   area compared (the SVG's size rounded down, as the web page does);
 * - `fonts.css`: `@font-face` rules for the bundled fonts as data URLs, made
 *   as conformance.ts's `fontFaces()` makes them.
 *
 * android/render-ref/rasterize.mjs then rasterizes the SVGs with headless
 * Chromium into `expected/<case>-<step>.png`, as the web page does in the
 * browser.
 *
 * Usage: RenderReferencesKt <golden/cases> <golden/expected> <outDir>
 */
fun main(args: Array<String>) {
    val cases = File(args[0])
    val expected = File(args[1])
    val out = File(args[2])
    out.deleteRecursively()
    File(out, "scenes").mkdirs()
    File(out, "upstream").mkdirs()
    val manifest = mutableListOf<JsonObject>()
    for (file in cases.listFiles()!!.filter { it.name.startsWith("render-") && it.name.endsWith(".json") }.sortedBy { it.nameWithoutExtension }) {
        val name = file.nameWithoutExtension
        val case = Json.parseToJsonElement(file.readText()).jsonObject
        val steps = Json.parseToJsonElement(File(expected, file.name).readText()).jsonObject.getValue("steps").jsonArray
        val input = case.getValue("input").toString()
        File(out, "scenes/$name.excalidraw").writeText(input)
        for ((step, opElement) in case.getValue("ops").jsonArray.withIndex()) {
            val op = opElement.jsonObject
            val upstreamSvg = (steps.getOrNull(step) as? JsonObject)?.get("svg")?.let { (it as? JsonPrimitive)?.content }
            // exporting a single frame isn't in the FFI's exportSvg (as conformance.ts)
            val frameId = op["exportingFrameId"]
            if (upstreamSvg == null || (frameId != null && frameId != JsonNull)) {
                println("$name $step: skipped (${if (upstreamSvg == null) "no SVG" else "single-frame export"})")
                continue
            }
            val config = op["config"]?.takeIf { it != JsonNull }?.toString()
            val doc = ExcalidrawDocument.open(input.toByteArray(), Mono)
            val layout = try {
                doc.exportCanvas(config)
            } finally {
                doc.destroy()
            }
            File(out, "upstream/$name-$step.svg").writeText(upstreamSvg)
            // the SVG's size in pixels, which may be fractional; only whole pixels are compared
            fun attr(n: String) = Regex("""<svg[^>]* $n="([\d.]+)"""").find(upstreamSvg)?.groupValues?.get(1)?.toDoubleOrNull()
            fun whole(v: Double?, fallback: Int) = v?.let { floor(it).toInt() }?.takeIf { it != 0 } ?: fallback
            manifest += JsonObject(
                mapOf(
                    "name" to JsonPrimitive(name),
                    "step" to JsonPrimitive(step),
                    "config" to (config?.let { JsonPrimitive(it) } ?: JsonNull),
                    "scene" to JsonPrimitive("$name.excalidraw"),
                    "width" to JsonPrimitive(layout.width.toInt()),
                    "height" to JsonPrimitive(layout.height.toInt()),
                    "compareWidth" to JsonPrimitive(whole(attr("width"), layout.width.toInt())),
                    "compareHeight" to JsonPrimitive(whole(attr("height"), layout.height.toInt())),
                ),
            )
            println("$name $step: ${layout.width}x${layout.height} ${config ?: ""}")
        }
    }
    File(out, "manifest.json").writeText(JsonArray(manifest).toString())
    File(out, "fonts.css").writeText(fontFaces())
}

/** Upstream's test-mode metrics, which the golden cases were made with: 10px per UTF-16 unit. */
object Mono : TextMeasurer {
    override fun lineWidth(text: String, font: String): Double = text.length * 10.0
}

/** conformance.ts `fontFaces()`: the bundled fonts as `@font-face` rules with data URLs. */
private fun fontFaces(): String = bundledFonts().joinToString("\n") { f ->
    val url = "data:font/ttf;base64," + Base64.getEncoder().encodeToString(f.data)
    val range = f.unicodeRanges.joinToString(",") { "U+${it.start.toString(16)}-${it.end.toString(16)}" }
    """@font-face{font-family:"${f.family}";src:url($url);${if (range.isNotEmpty()) "unicode-range:$range;" else ""}}"""
}
