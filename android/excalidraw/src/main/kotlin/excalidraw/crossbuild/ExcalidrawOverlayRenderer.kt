package excalidraw.crossbuild

import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import org.json.JSONObject
import uniffi.excalidraw_crossbuild_ffi.ExcalidrawDocument
import uniffi.excalidraw_crossbuild_ffi.FocusPointHandle
import uniffi.excalidraw_crossbuild_ffi.PointerKind
import uniffi.excalidraw_crossbuild_ffi.ScenePoint

/**
 * Draws the editor's interactive overlays of an [ExcalidrawDocument], so an
 * app need not: the rubber band of a box selection, the selection borders,
 * the multi-selection box, the transform handles (rounded squares and the
 * round rotation handle), the line editor's point handles, the focus points
 * of a bound arrow, snap lines, the lasso trail, and in the crop editor the
 * faded uncropped image and the crop marks.
 *
 * A port of the web editor's `paintOverlay` (web/packages/
 * excalidraw-crossbuild-lit/src/excalidraw-editor.ts), which follows upstream's
 * `renderInteractiveScene` (renderer/interactiveScene.ts): the same colours,
 * dashes and shapes, with widths and dashes in screen px (CSS px, so
 * [screenDensity] device pixels).
 *
 * Call [draw] after the scene, with [canvas] already carrying the view
 * transform [view] (scene to canvas pixels), as for
 * [ExcalidrawCanvasRenderer.draw].
 *
 * @param images the bitmaps of the document's files (the same source
 *   [ExcalidrawCanvasRenderer] uses, e.g. [SceneImages.fromDocument]), for
 *   the uncropped image in the crop editor; null to leave it out.
 */
class ExcalidrawOverlayRenderer(private val images: ImageSource? = null) {
    /**
     * Device pixels per screen px (CSS px): `DisplayMetrics.density` for a
     * view's canvas, as [ExcalidrawCanvasRenderer.screenDensity].
     */
    var screenDensity: Float = 1f

    private val values = FloatArray(9)
    private val path = Path()
    private val rect = RectF()

    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE }
    private val fill = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val bitmapPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)

    /**
     * Draws [doc]'s overlays on [canvas], whose matrix already includes
     * [view]. Transform handles are those sized for [pointer] (see
     * [ExcalidrawDocument.selectionOverlay]); [dark] picks the dark theme's
     * colours (the snap lines).
     */
    fun draw(canvas: Canvas, doc: ExcalidrawDocument, view: Matrix, pointer: PointerKind? = null, dark: Boolean = false) {
        val s = ItemBitmapCache.scaleOf(view, values)
        val viewScale = if (s > 0f && s.isFinite()) s else 1f
        // the web editor's `_zoom`: scene units to screen (CSS) px
        val z = viewScale / screenDensity
        canvas.save()
        stroke.color = ACCENT
        stroke.strokeWidth = 1f / z
        stroke.pathEffect = null

        paintSelectionBox(canvas, doc, z)

        val cropping = doc.croppingElementId()
        val image = cropping?.let { imageElement(doc, it) }
        val cropEditor = cropping != null && !doc.isCropping()
        if (cropEditor && image != null) paintUncropped(canvas, image)

        val overlay = doc.selectionOverlay(pointer)
        for (b in overlay.borders) {
            canvas.save()
            canvas.rotate(Math.toDegrees(b.angle).toFloat(), b.cx.toFloat(), b.cy.toFloat())
            stroke.pathEffect = if (b.dashed) DashPathEffect(floatArrayOf(8f / z, 4f / z), 0f) else null
            // in the crop editor, the border hugs the image (interactiveScene.ts)
            val p = if (cropping != null) 0.0 else b.padding
            rect.set((b.x1 - p).toFloat(), (b.y1 - p).toFloat(), (b.x2 + p).toFloat(), (b.y2 + p).toFloat())
            canvas.drawRect(rect, stroke)
            canvas.restore()
        }
        stroke.pathEffect = null
        overlay.multiSelectionBox?.let { m ->
            val p = m.padding
            stroke.pathEffect = DashPathEffect(floatArrayOf(2f / z, 2f / z), 0f)
            rect.set((m.x1 - p).toFloat(), (m.y1 - p).toFloat(), (m.x2 + p).toFloat(), (m.y2 + p).toFloat())
            canvas.drawRect(rect, stroke)
            stroke.pathEffect = null
        }
        // upstream's renderTransformHandles: the rotation handle a circle,
        // the others rounded squares (not rotated with the selection), filled
        // white and stroked; in the crop editor, crop marks replace them
        if (cropping == null) {
            fill.color = WHITE
            for (h in overlay.handles) {
                if (h.handle == "rotation") {
                    val cx = (h.x + h.width / 2).toFloat()
                    val cy = (h.y + h.height / 2).toFloat()
                    val r = (h.width / 2).toFloat()
                    canvas.drawCircle(cx, cy, r, fill)
                    canvas.drawCircle(cx, cy, r, stroke)
                } else {
                    rect.set(h.x.toFloat(), h.y.toFloat(), (h.x + h.width).toFloat(), (h.y + h.height).toFloat())
                    val r = 2f / z
                    canvas.drawRoundRect(rect, r, r, fill)
                    canvas.drawRoundRect(rect, r, r, stroke)
                }
            }
        }

        if (cropEditor && image != null) paintCropHandles(canvas, image, z)
        paintFocusPoints(canvas, overlay.focusPoints, z)
        paintSnapLines(canvas, doc, z, dark)
        paintLasso(canvas, doc.lassoPath(), z)
        paintLineHandles(canvas, doc, z)
        canvas.restore()
    }

    /**
     * The rubber band of a box selection: upstream's `renderSelectionElement`
     * (renderer/interactiveScene.ts), filled `rgba(0, 0, 200, 0.04)` and
     * stroked in the selection colour, 1 px wide.
     */
    private fun paintSelectionBox(canvas: Canvas, doc: ExcalidrawDocument, z: Float) {
        val b = doc.selectionBox() ?: return
        rect.set(b.x1.toFloat(), b.y1.toFloat(), b.x2.toFloat(), b.y2.toFloat())
        fill.color = SELECTION_FILL
        canvas.drawRect(rect, fill)
        stroke.strokeWidth = 1f / z
        canvas.drawRect(rect, stroke)
    }

    /** The line editor's point handles and the hovered point's highlight. */
    private fun paintLineHandles(canvas: Canvas, doc: ExcalidrawDocument, z: Float) {
        val lines = doc.lineEditorHandles() ?: return
        stroke.color = ACCENT
        stroke.strokeWidth = 1f / z
        stroke.pathEffect = null
        for (p in lines.handles) {
            val x = p.x.toFloat()
            val y = p.y.toFloat()
            val r = p.radius.toFloat()
            if (p.midpoint) {
                fill.color = MIDPOINT_FILL
                canvas.drawCircle(x, y, r, fill)
            } else {
                fill.color = if (p.selected) ACCENT else WHITE
                canvas.drawCircle(x, y, r, fill)
                canvas.drawCircle(x, y, r, stroke)
            }
        }
        val hx = lines.highlightX
        val hy = lines.highlightY
        if (hx != null && hy != null) {
            fill.color = HIGHLIGHT_FILL
            canvas.drawCircle(hx.toFloat(), hy.toFloat(), 10f / z, fill)
        }
    }

    /**
     * The lasso trail: upstream's `LassoTrail` (lasso/index.ts), stroked in
     * the selection colour with dashes "7 7" and filled with it at alpha
     * 0.05, 1 px wide.
     *
     * DEVIATION: upstream draws a tapered perfect-freehand outline whose
     * dashes march; here, as in the web editor, a static dashed polyline.
     */
    private fun paintLasso(canvas: Canvas, points: List<ScenePoint>?, z: Float) {
        if (points == null || points.size < 2) return
        path.reset()
        path.moveTo(points[0].x.toFloat(), points[0].y.toFloat())
        for (i in 1 until points.size) path.lineTo(points[i].x.toFloat(), points[i].y.toFloat())
        fill.color = LASSO_FILL
        canvas.drawPath(path, fill)
        stroke.color = ACCENT
        stroke.strokeWidth = 1f / z
        stroke.pathEffect = DashPathEffect(floatArrayOf(7f / z, 7f / z), 10f / z)
        canvas.drawPath(path, stroke)
        stroke.pathEffect = null
    }

    /**
     * The snap lines of the drag in progress: upstream's `renderSnaps`
     * (renderer/renderSnaps.ts), `#ff6b6b` (`#ff9090` dark), 1 px wide;
     * geometry from [OverlayGeometry.snapLineSegments].
     */
    private fun paintSnapLines(canvas: Canvas, doc: ExcalidrawDocument, z: Float, dark: Boolean) {
        val lines = doc.snapLines()
        if (lines.isEmpty()) return
        val segments = OverlayGeometry.snapLineSegments(lines, z)
        stroke.color = if (dark) SNAP_DARK else SNAP_LIGHT
        stroke.strokeWidth = 1f / z
        stroke.pathEffect = null
        canvas.drawLines(segments, stroke)
        stroke.color = ACCENT
    }

    /**
     * The focus point handles of a selected bound arrow: upstream's
     * `renderFocusPointIndicator` (renderer/interactiveScene.ts).
     */
    private fun paintFocusPoints(canvas: Canvas, points: List<FocusPointHandle>, z: Float) {
        if (points.isEmpty()) return
        for (f in points) {
            val x = f.x.toFloat()
            val y = f.y.toFloat()
            if (f.highlighted) {
                fill.color = HIGHLIGHT_FILL
                canvas.drawCircle(x, y, 10f / z, fill) // POINT_HANDLE_SIZE
            }
            stroke.color = FOCUS_STROKE
            stroke.strokeWidth = 1f / z
            stroke.pathEffect = DashPathEffect(floatArrayOf(4f / z, 4f / z), 0f)
            canvas.drawLine(f.arrowX.toFloat(), f.arrowY.toFloat(), x, y, stroke)
            stroke.pathEffect = null
            fill.color = if (f.hovered) FOCUS_HOVERED else FOCUS_FILL
            canvas.drawCircle(x, y, f.radius.toFloat(), fill)
            canvas.drawCircle(x, y, f.radius.toFloat(), stroke)
        }
        stroke.color = ACCENT
    }

    /** What the overlays need of an image element. */
    private class ImageInfo(
        val x: Double,
        val y: Double,
        val width: Double,
        val height: Double,
        val angle: Double,
        val scaleX: Double,
        val scaleY: Double,
        val fileId: String?,
        val crop: JSONObject?,
    )

    /** The image element [id], if it is one. */
    private fun imageElement(doc: ExcalidrawDocument, id: String): ImageInfo? {
        val json = doc.elementJson(id) ?: return null
        val el = try {
            JSONObject(json)
        } catch (e: org.json.JSONException) {
            return null
        }
        if (el.optString("type") != "image") return null
        val scale = el.optJSONArray("scale")
        return ImageInfo(
            el.optDouble("x", 0.0),
            el.optDouble("y", 0.0),
            el.optDouble("width", 0.0),
            el.optDouble("height", 0.0),
            el.optDouble("angle", 0.0),
            scale?.optDouble(0, 1.0) ?: 1.0,
            scale?.optDouble(1, 1.0) ?: 1.0,
            el.optString("fileId").takeIf { it.isNotEmpty() && !el.isNull("fileId") },
            el.optJSONObject("crop"),
        )
    }

    /**
     * In the crop editor, a cropped image's whole picture at 10% opacity
     * under the crop: upstream's `getUncroppedImageElement` drawn at
     * `globalAlpha = 0.1` (renderElement.ts), in the element's frame
     * (rotated about its centre, flipped by `scale`). Nothing until the
     * file's bitmap is available.
     */
    private fun paintUncropped(canvas: Canvas, el: ImageInfo) {
        val crop = el.crop ?: return
        val fileId = el.fileId ?: return
        val r = OverlayGeometry.uncroppedRect(
            el.width, el.height,
            crop.optDouble("x", 0.0), crop.optDouble("y", 0.0),
            crop.optDouble("width", 0.0), crop.optDouble("height", 0.0),
            crop.optDouble("naturalWidth", 0.0), crop.optDouble("naturalHeight", 0.0),
        ) ?: return
        val bitmap = images?.bitmap(fileId) ?: return
        canvas.save()
        canvas.translate((el.x + el.width / 2).toFloat(), (el.y + el.height / 2).toFloat())
        canvas.rotate(Math.toDegrees(el.angle).toFloat())
        canvas.scale(el.scaleX.toFloat(), el.scaleY.toFloat())
        rect.set(r[0], r[1], r[0] + r[2], r[1] + r[3])
        bitmapPaint.alpha = (0.1f * 255).toInt()
        canvas.drawBitmap(bitmap, null, rect, bitmapPaint)
        canvas.restore()
    }

    /**
     * The crop editor's marks: upstream's `renderCropHandles`
     * (interactiveScene.ts), an "L" at each corner, 20 px long and 3 px wide,
     * in the selection colour, rotated with the element; geometry from
     * [OverlayGeometry.cropMarks].
     */
    private fun paintCropHandles(canvas: Canvas, el: ImageInfo, z: Float) {
        canvas.save()
        canvas.translate((el.x + el.width / 2).toFloat(), (el.y + el.height / 2).toFloat())
        canvas.rotate(Math.toDegrees(el.angle).toFloat())
        stroke.color = ACCENT
        stroke.strokeWidth = OverlayGeometry.cropMarkWidth(z)
        stroke.pathEffect = null
        for (m in OverlayGeometry.cropMarks(el.width, el.height, z)) {
            path.reset()
            path.moveTo(m[0], m[1])
            path.lineTo(m[2], m[3])
            path.lineTo(m[4], m[5])
            canvas.drawPath(path, stroke)
        }
        stroke.strokeWidth = 1f / z
        canvas.restore()
    }

    companion object {
        /** Upstream's selection colour, `#6965db`. */
        const val ACCENT: Int = 0xFF6965DB.toInt()
        private const val WHITE: Int = 0xFFFFFFFF.toInt()
        private const val SELECTION_FILL: Int = 0x0A0000C8 // rgba(0, 0, 200, 0.04)
        private const val LASSO_FILL: Int = 0x0D6965DB // rgba(105, 101, 219, 0.05)
        private const val HIGHLIGHT_FILL: Int = 0x666965DB // rgba(105, 101, 219, 0.4)
        private const val MIDPOINT_FILL: Int = 0xB3B197FC.toInt() // rgba(177, 151, 252, 0.7)
        private const val FOCUS_STROKE: Int = 0x998683E2.toInt() // rgba(134, 131, 226, 0.6)
        private const val FOCUS_HOVERED: Int = 0xE68683E2.toInt() // rgba(134, 131, 226, 0.9)
        private const val FOCUS_FILL: Int = 0xE6FFFFFF.toInt() // rgba(255, 255, 255, 0.9)
        private const val SNAP_LIGHT: Int = 0xFFFF6B6B.toInt()
        private const val SNAP_DARK: Int = 0xFFFF9090.toInt()
    }
}
