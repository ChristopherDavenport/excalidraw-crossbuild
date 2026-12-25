package excalidraw.crossbuild.jvm

import excalidraw.crossbuild.OverlayGeometry
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.excalidraw_crossbuild_ffi.ScenePoint
import uniffi.excalidraw_crossbuild_ffi.SnapDirection
import uniffi.excalidraw_crossbuild_ffi.SnapLineKind
import uniffi.excalidraw_crossbuild_ffi.SnapLineRecord

/** [OverlayGeometry]: the web editor's overlay geometry (excalidraw-editor.ts). */
class OverlayGeometryTest {
    private fun pt(x: Double, y: Double) = ScenePoint(x, y)

    @Test
    fun pointsSnapLineIsALineAndACrossPerPoint() {
        val seg = OverlayGeometry.snapLineSegments(
            listOf(SnapLineRecord(SnapLineKind.POINTS, listOf(pt(0.0, 0.0), pt(5.0, 0.0), pt(10.0, 0.0)), null)),
            2f,
        )
        // 1 line + 3 crosses × 2 strokes, 4 floats each
        assertEquals(7 * 4, seg.size)
        assertArrayEquals(floatArrayOf(0f, 0f, 10f, 0f), seg.copyOfRange(0, 4), 0f)
        // cross arms are 2 px: 1 scene unit at zoom 2
        assertArrayEquals(floatArrayOf(-1f, -1f, 1f, 1f, 1f, -1f, -1f, 1f), seg.copyOfRange(4, 12), 0f)
    }

    @Test
    fun pointerSnapLineIsACrossAndALine() {
        val seg = OverlayGeometry.snapLineSegments(
            listOf(SnapLineRecord(SnapLineKind.POINTER, listOf(pt(1.0, 2.0), pt(1.0, 9.0)), null)),
            1f,
        )
        assertEquals(3 * 4, seg.size)
        assertArrayEquals(floatArrayOf(1f, 2f, 1f, 9f), seg.copyOfRange(8, 12), 0f)
    }

    @Test
    fun horizontalGapMark() {
        val seg = OverlayGeometry.snapLineSegments(
            listOf(SnapLineRecord(SnapLineKind.GAP, listOf(pt(0.0, 10.0), pt(40.0, 10.0)), SnapDirection.HORIZONTAL)),
            1f,
        )
        assertArrayEquals(
            floatArrayOf(
                0f, 2f, 0f, 18f, // end tick, 8 px each way
                18f, 6f, 18f, 14f, // middle ticks, quarter either side of 20
                22f, 6f, 22f, 14f,
                40f, 2f, 40f, 18f,
                0f, 10f, 40f, 10f,
            ),
            seg,
            0f,
        )
    }

    @Test
    fun verticalGapMarkAndEmptyLines() {
        val seg = OverlayGeometry.snapLineSegments(
            listOf(
                SnapLineRecord(SnapLineKind.GAP, listOf(pt(5.0, 0.0), pt(5.0, 20.0)), SnapDirection.VERTICAL),
                SnapLineRecord(SnapLineKind.POINTS, emptyList(), null),
                SnapLineRecord(SnapLineKind.GAP, listOf(pt(0.0, 0.0)), SnapDirection.VERTICAL),
            ),
            2f,
        )
        assertArrayEquals(
            floatArrayOf(
                1f, 0f, 9f, 0f,
                3f, 9f, 7f, 9f,
                3f, 11f, 7f, 11f,
                1f, 20f, 9f, 20f,
                5f, 0f, 5f, 20f,
            ),
            seg,
            0f,
        )
    }

    @Test
    fun cropMarksSitOutsideTheCorners() {
        val marks = OverlayGeometry.cropMarks(100.0, 50.0, 1f)
        assertEquals(4, marks.size)
        // top left: corner at (-51.5, -26.5), arms 20 long down and right
        assertArrayEquals(floatArrayOf(-51.5f, -6.5f, -51.5f, -26.5f, -31.5f, -26.5f), marks[0], 1e-5f)
        // bottom right
        assertArrayEquals(floatArrayOf(51.5f, 6.5f, 51.5f, 26.5f, 31.5f, 26.5f), marks[2], 1e-5f)
        assertEquals(1.5f, OverlayGeometry.cropMarkWidth(2f), 0f)
        val zoomed = OverlayGeometry.cropMarks(100.0, 50.0, 2f)
        assertArrayEquals(floatArrayOf(50.75f, -15.75f, 50.75f, -25.75f, 40.75f, -25.75f), zoomed[1], 1e-5f)
    }

    @Test
    fun uncroppedRectScalesWithTheCrop() {
        // a 200×100 picture cropped to its 100×50 middle, shown 50×25
        val r = OverlayGeometry.uncroppedRect(50.0, 25.0, 50.0, 25.0, 100.0, 50.0, 200.0, 100.0)!!
        assertArrayEquals(floatArrayOf(-50f, -25f, 100f, 50f), r, 1e-5f)
        assertNull(OverlayGeometry.uncroppedRect(50.0, 25.0, 0.0, 0.0, 0.0, 50.0, 200.0, 100.0))
    }
}
