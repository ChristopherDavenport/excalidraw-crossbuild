package excalidraw.crossbuild

import uniffi.excalidraw_crossbuild_ffi.SnapDirection
import uniffi.excalidraw_crossbuild_ffi.SnapLineKind
import uniffi.excalidraw_crossbuild_ffi.SnapLineRecord

/**
 * The pure geometry of [ExcalidrawOverlayRenderer]'s overlays, with no
 * android.* so the host JVM tests can run it. Lengths given in screen px
 * (CSS px) are divided by [zoom], the scene-to-CSS-px scale, as the web
 * editor (`excalidraw-editor.ts`) does with its `_zoom`.
 */
object OverlayGeometry {
    /**
     * The segments that draw the snap lines [lines], as `x1, y1, x2, y2`
     * quadruples in scene coordinates: upstream's `renderSnaps`
     * (renderer/renderSnaps.ts), as the web editor's `paintSnapLines`.
     * Points: a line through first and last and a 2 px cross at each point;
     * pointer: a cross at the first and a line to the second; gap: the
     * "equal gap" mark (8 px end ticks, two 4 px middle ticks, the line).
     */
    fun snapLineSegments(lines: List<SnapLineRecord>, zoom: Float): FloatArray {
        val out = ArrayList<Float>()
        fun line(ax: Double, ay: Double, bx: Double, by: Double) {
            out += ax.toFloat(); out += ay.toFloat(); out += bx.toFloat(); out += by.toFloat()
        }
        fun cross(x: Double, y: Double) {
            val s = 2.0 / zoom
            line(x - s, y - s, x + s, y + s)
            line(x + s, y - s, x - s, y + s)
        }
        for (l in lines) {
            val pts = l.points
            if (pts.isEmpty()) continue
            when (l.kind) {
                SnapLineKind.POINTS -> {
                    if (pts.size > 1) line(pts[0].x, pts[0].y, pts.last().x, pts.last().y)
                    for (p in pts) cross(p.x, p.y)
                }
                SnapLineKind.POINTER -> {
                    cross(pts[0].x, pts[0].y)
                    if (pts.size > 1) line(pts[0].x, pts[0].y, pts[1].x, pts[1].y)
                }
                else -> if (pts.size > 1) {
                    // renderGapSnapLine
                    val from = pts[0]
                    val to = pts[1]
                    val full = 8.0 / zoom
                    val half = full / 2
                    val quarter = full / 4
                    if (l.direction == SnapDirection.HORIZONTAL) {
                        val midX = (from.x + to.x) / 2
                        line(from.x, from.y - full, from.x, from.y + full)
                        line(midX - quarter, from.y - half, midX - quarter, from.y + half)
                        line(midX + quarter, from.y - half, midX + quarter, from.y + half)
                        line(to.x, to.y - full, to.x, to.y + full)
                        line(from.x, from.y, to.x, to.y)
                    } else {
                        val midY = (from.y + to.y) / 2
                        line(from.x - full, from.y, from.x + full, from.y)
                        line(from.x - half, midY - quarter, from.x + half, midY - quarter)
                        line(from.x - half, midY + quarter, from.x + half, midY + quarter)
                        line(to.x - full, to.y, to.x + full, to.y)
                        line(from.x, from.y, to.x, to.y)
                    }
                }
            }
        }
        return out.toFloatArray()
    }

    /** The crop marks' stroke width in scene units: 3 px on screen. */
    fun cropMarkWidth(zoom: Float): Float = 3f / zoom

    /**
     * The crop editor's marks for an image [width] × [height]: upstream's
     * `renderCropHandles` (interactiveScene.ts), as the web editor's
     * `paintCropHandles`. One "L" per corner (top left, top right, bottom
     * right, bottom left), each three points `x0, y0, x1, y1, x2, y2` in the
     * element's frame centred on its centre (rotate by the element's angle):
     * 20 px arms, the corner outside the image by half the 3 px width.
     */
    fun cropMarks(width: Double, height: Double, zoom: Float): List<FloatArray> {
        val lw = cropMarkWidth(zoom).toDouble()
        val len = 20.0 / zoom
        val hw = width / 2
        val hh = height / 2
        return listOf(-1 to -1, 1 to -1, 1 to 1, -1 to 1).map { (sx, sy) ->
            val x = sx * (hw + lw / 2)
            val y = sy * (hh + lw / 2)
            floatArrayOf(
                x.toFloat(), (y - sy * len).toFloat(),
                x.toFloat(), y.toFloat(),
                (x - sx * len).toFloat(), y.toFloat(),
            )
        }
    }

    /**
     * Where a cropped image's whole picture goes under the crop, as
     * `left, top, width, height` in the element's frame centred on its
     * centre (the web editor's `paintUncropped`, upstream's
     * `getUncroppedImageElement`): the picture scaled as the crop is, its
     * top left the crop's offset (scaled) up and left of the element's.
     * Null for an empty crop.
     */
    fun uncroppedRect(
        width: Double,
        height: Double,
        cropX: Double,
        cropY: Double,
        cropWidth: Double,
        cropHeight: Double,
        naturalWidth: Double,
        naturalHeight: Double,
    ): FloatArray? {
        if (cropWidth <= 0 || cropHeight <= 0 || naturalWidth <= 0 || naturalHeight <= 0) return null
        val w = (width * naturalWidth) / cropWidth
        val h = (height * naturalHeight) / cropHeight
        return floatArrayOf(
            (-width / 2 - (cropX * w) / naturalWidth).toFloat(),
            (-height / 2 - (cropY * h) / naturalHeight).toFloat(),
            w.toFloat(),
            h.toFloat(),
        )
    }
}
