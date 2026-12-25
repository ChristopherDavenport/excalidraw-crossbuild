package excalidraw.crossbuild

import android.graphics.Paint
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_crossbuild_ffi.DrawPrimitive
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument

/**
 * The bundled fonts as Android draws them: the width Android's text engine
 * gives a line in the bundled typeface should match the width the core
 * measured (with the same font files), or drawn text would not fit its
 * layout.
 */
@RunWith(AndroidJUnit4::class)
class FontsTest {
    private val fonts = ExcalidrawFonts(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir)

    @Test
    fun androidWidthsMatchCoreMeasurement() {
        val samples = listOf(
            5 to "Hello, world", 5 to "The quick brown fox", 1 to "Virgil text", 2 to "Helvetica text",
            3 to "Cascadia code()", 6 to "Nunito sans", 7 to "Lilita One", 8 to "Comic Shanns", 9 to "Liberation",
            5 to "Ünïcödé café", 5 to "Привет мир", 5 to "Wi-Fi AVA fi",
        )
        val paint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply { textSize = 20f; isLinearText = true; hinting = Paint.HINTING_OFF }
        val doc = ExcalidrawDocument.newEmpty()
        val report = StringBuilder()
        var worst = 0.0
        for ((family, text) in samples) {
            val id = doc.createElement("text", """{"x":0,"y":0,"text":"","fontFamily":$family,"fontSize":20}""")
            doc.setText(id, text)
            val core = Json.parseToJsonElement(doc.elementJson(id)!!).jsonObject.getValue("width").jsonPrimitive.double
            val prim = doc.displayList(false).items.first { it.elementId == id }.primitives[0] as DrawPrimitive.Text
            val android = fonts.runs(prim.text, prim.fontFamily).sumOf { r ->
                paint.typeface = r.typeface
                ExcalidrawCanvasRenderer.advance(paint, r.text).toDouble()
            }
            val d = android - core
            worst = maxOf(worst, kotlin.math.abs(d))
            report.append(String.format("%-28s %-50s core %8.3f android %8.3f diff %+.3f\n", "font $family '$text'", prim.fontFamily, core, android, d))
        }
        Log.i("ExcalidrawTest", "text widths (20px):\n$report")
        println(report)
        assertTrue("widths differ by up to $worst px:\n$report", worst < 0.1)
    }

    @Test
    fun runsFollowUnicodeRange() {
        val runs = fonts.runs("abc Привет", "Excalifont, Xiaolai, sans-serif, Segoe UI Emoji")
        // Latin and Cyrillic are separate Excalifont subsets
        assertEquals(listOf("abc ", "Привет"), runs.map { it.text })
        // No bundled face has the emoji; it lands in a face whose range is all
        // of Unicode (Liberation Sans for sans-serif), and Android's font
        // fallback draws it from the system emoji font.
        val emoji = fonts.runs("hi 😀", "Excalifont, Xiaolai, sans-serif, Segoe UI Emoji")
        assertEquals(listOf("hi ", "😀"), emoji.map { it.text })
        val p = Paint().apply { typeface = emoji.last().typeface; textSize = 20f }
        assertTrue(p.measureText("😀") > 10f)
    }
}
