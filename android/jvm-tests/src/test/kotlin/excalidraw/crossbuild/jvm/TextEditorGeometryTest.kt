package excalidraw.crossbuild.jvm

import excalidraw.crossbuild.TextEditorGeometry
import org.junit.Assert.assertEquals
import org.junit.Test

/** [TextEditorGeometry]: the web text editor's tables and layout (text-editor.ts). */
class TextEditorGeometryTest {
    @Test
    fun fontFamilyCssMatchesTheWebEditor() {
        assertEquals("Excalifont, Xiaolai, sans-serif, Segoe UI Emoji", TextEditorGeometry.fontFamilyCss(5))
        assertEquals("Excalifont, Xiaolai, sans-serif, Segoe UI Emoji", TextEditorGeometry.fontFamilyCss(null))
        assertEquals("Cascadia, monospace, Segoe UI Emoji", TextEditorGeometry.fontFamilyCss(3))
        assertEquals("\"Comic Shanns\", monospace, Segoe UI Emoji", TextEditorGeometry.fontFamilyCss(8))
        assertEquals("\"Lilita One\", sans-serif, Segoe UI Emoji", TextEditorGeometry.fontFamilyCss(7))
        assertEquals("Segoe UI Emoji", TextEditorGeometry.fontFamilyCss(42))
        assertEquals("\"My Font\", Xiaolai, sans-serif, Segoe UI Emoji", TextEditorGeometry.fontFamilyCss(null, "My Font"))
    }

    @Test
    fun lineHeights() {
        assertEquals(1.25, TextEditorGeometry.lineHeightOf(5), 0.0)
        assertEquals(1.15, TextEditorGeometry.lineHeightOf(2), 0.0)
        assertEquals(1.35, TextEditorGeometry.lineHeightOf(6), 0.0)
        assertEquals(1.25, TextEditorGeometry.lineHeightOf(99), 0.0)
        assertEquals(1.25, TextEditorGeometry.lineHeightOf(null), 0.0)
    }

    @Test
    fun labelBoxByContainerType() {
        assertEquals(90.0 to 40.0, TextEditorGeometry.labelBox("rectangle", 100.0, 50.0))
        // round(50 * √2) = 71, round(25 * √2) = 35
        assertEquals(61.0 to 25.0, TextEditorGeometry.labelBox("ellipse", 100.0, 50.0))
        assertEquals(40.0 to 15.0, TextEditorGeometry.labelBox("diamond", 100.0, 50.0))
    }

    private val identity: (Double, Double) -> Pair<Double, Double> = { x, y -> x to y }

    @Test
    fun labelIsCenteredInItsContainer() {
        val box = TextEditorGeometry.layout(
            zoom = 1.0, toView = identity,
            container = TextEditorGeometry.Container("rectangle", 0.0, 0.0, 100.0, 50.0),
            at = null, existing = false, x = 0.0, y = 0.0, width = 0.0, height = 0.0,
            textAlign = "center", verticalAlign = "middle",
            lineHeightPx = 25.0, contentWidth = 90.0, contentHeight = 10.0,
        )
        assertEquals(TextEditorGeometry.Box(5.0, 12.5, 90.0, 25.0, 50.0, 25.0), box)
    }

    @Test
    fun labelAlignedTopAndBottom() {
        val c = TextEditorGeometry.Container("rectangle", 0.0, 0.0, 100.0, 50.0)
        fun top(align: String) = TextEditorGeometry.layout(
            2.0, identity, c, null, true, 0.0, 0.0, 0.0, 0.0, "left", align, 20.0, 180.0, 30.0,
        ).top
        // room 40 × 2 = 80 around the center 25
        assertEquals(-15.0, top("top"), 0.0)
        assertEquals(35.0, top("bottom"), 0.0)
    }

    @Test
    fun newTextGrowsFromItsAnchor() {
        val toView: (Double, Double) -> Pair<Double, Double> = { x, y -> (x - 10) * 2 to (y - 20) * 2 }
        val left = TextEditorGeometry.layout(
            2.0, toView, null, 30.0 to 40.0, false, 30.0, 40.0, 0.0, 0.0, "left", "top", 50.0, 99.0, 0.0,
        )
        assertEquals(TextEditorGeometry.Box(40.0, 40.0, 100.0, 50.0, 90.0, 65.0), left)
        val center = TextEditorGeometry.layout(
            2.0, toView, null, 30.0 to 40.0, false, 30.0, 40.0, 0.0, 0.0, "center", "top", 50.0, 99.0, 0.0,
        )
        assertEquals(-10.0, center.left, 0.0)
        val right = TextEditorGeometry.layout(
            2.0, toView, null, 30.0 to 40.0, false, 30.0, 40.0, 0.0, 0.0, "right", "top", 50.0, 99.0, 0.0,
        )
        assertEquals(-60.0, right.left, 0.0)
    }

    @Test
    fun existingTextTurnsAboutItsCenter() {
        val box = TextEditorGeometry.layout(
            1.0, identity, null, null, true, 10.0, 20.0, 60.0, 30.0, "right", "top", 25.0, 59.0, 25.0,
        )
        // anchored at its right edge (70), turning about (40, 35)
        assertEquals(TextEditorGeometry.Box(10.0, 20.0, 60.0, 25.0, 40.0, 35.0), box)
    }
}
