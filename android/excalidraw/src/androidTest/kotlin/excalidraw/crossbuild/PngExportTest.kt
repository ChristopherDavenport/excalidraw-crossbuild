package excalidraw.crossbuild

import android.graphics.BitmapFactory
import android.graphics.Color
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument

/** [ExcalidrawPngExport]: the bitmap's size and pixels, and the embedded scene. */
@RunWith(AndroidJUnit4::class)
class PngExportTest {
    private val fonts = ExcalidrawFonts(InstrumentationRegistry.getInstrumentation().targetContext.cacheDir)

    private fun scene(): ExcalidrawDocument {
        val doc = ExcalidrawDocument.newEmpty()
        doc.setViewBackgroundColor("#ffc9c9")
        doc.createElement(
            "rectangle",
            """{"x":0,"y":0,"width":100,"height":50,"backgroundColor":"#1971c2","fillStyle":"solid"}""",
        )
        return doc
    }

    private fun assertColor(expected: Int, actual: Int) {
        val close = listOf(Color::red, Color::green, Color::blue).all { c ->
            Math.abs(c(expected) - c(actual)) <= 3
        } && Color.alpha(actual) == 255
        assertTrue("expected #%06x, got #%08x".format(expected and 0xffffff, actual), close)
    }

    @Test
    fun exportsAtScaleWithBackgroundAndEmbeddedScene() {
        val doc = scene()
        val layout = doc.exportCanvas("""{"scale":2}""")
        // (content + 2 × the default padding of 10) × scale
        assertEquals(240u, layout.width)
        assertEquals(140u, layout.height)

        val png = ExcalidrawPngExport.export(doc, fonts, """{"scale":2}""", embedScene = true)
        val bitmap = BitmapFactory.decodeByteArray(png, 0, png.size)
        assertEquals(240, bitmap.width)
        assertEquals(140, bitmap.height)
        assertColor(0xffc9c9, bitmap.getPixel(3, 3))
        assertColor(0x1971c2, bitmap.getPixel(120, 70))

        val reopened = ExcalidrawDocument.open(png)
        assertEquals(doc.elementIds(), reopened.elementIds())
        assertEquals("#ffc9c9", reopened.viewBackgroundColor())
    }

    @Test
    fun transparentExportLeavesTheBackgroundEmpty() {
        val doc = scene()
        val layout = doc.exportCanvas("""{"canvasBackgroundColor":false}""")
        assertNull(layout.background)
        val png = ExcalidrawPngExport.export(doc, fonts, """{"canvasBackgroundColor":false}""")
        val bitmap = BitmapFactory.decodeByteArray(png, 0, png.size)
        assertNotNull(bitmap)
        assertEquals(0, Color.alpha(bitmap.getPixel(2, 2)))
        assertColor(0x1971c2, bitmap.getPixel(60, 35))
    }
}
