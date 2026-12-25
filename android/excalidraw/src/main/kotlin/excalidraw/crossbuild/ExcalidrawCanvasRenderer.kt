package excalidraw.crossbuild

import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Picture
import android.graphics.RectF
import uniffi.excalidraw_crossbuild_ffi.DisplayItem
import uniffi.excalidraw_crossbuild_ffi.DisplayList
import uniffi.excalidraw_crossbuild_ffi.DrawFill
import uniffi.excalidraw_crossbuild_ffi.DrawPrimitive
import uniffi.excalidraw_crossbuild_ffi.DrawStroke
import uniffi.excalidraw_crossbuild_ffi.FillRule
import uniffi.excalidraw_crossbuild_ffi.FrameClip
import uniffi.excalidraw_crossbuild_ffi.PathCommand
import uniffi.excalidraw_crossbuild_ffi.TextAnchor
import java.util.IdentityHashMap
import kotlin.math.roundToInt

/**
 * Paints a [DisplayList] (scene coordinates) onto an Android [Canvas],
 * following the replay rules documented in crates/excalidraw-crossbuild-ffi/src/render.rs:
 * fill with the background, then per item: save, clip to `frameClip` (scene
 * coordinates), apply `transform`, cut out `clipOut` (local coordinates),
 * open a layer with the item's `opacity`, draw the primitives, restore.
 *
 * Set up the view (pan/zoom) on the canvas before calling [draw]: scene point
 * (x, y) is drawn at the canvas' current matrix applied to (x, y).
 *
 * [draw] draws every primitive each time; [drawCached] replays unchanged
 * items from recorded pictures, and [drawBitmaps] draws them from bitmaps
 * at the current zoom, for the lists of a [DisplayListMirror].
 *
 * Not thread-safe (reuses paints, paths and the picture cache); use one
 * instance per thread.
 */
class ExcalidrawCanvasRenderer(
    private val fonts: ExcalidrawFonts,
    var images: ImageSource = ImageSource { null },
) {
    private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.FILL }
    private val strokePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        // SVG export: stroke-linecap="round"; the join is the SVG/canvas
        // default, miter with limit 4 (canvas: 10, which rough paths never hit)
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.MITER
        strokeMiter = 4f
    }
    private val textPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        textAlign = Paint.Align.LEFT
        isLinearText = true
        hinting = Paint.HINTING_OFF
    }
    private val imagePaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG)
    private val labelPaint = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG).apply {
        textAlign = Paint.Align.LEFT
    }

    /**
     * Canvas pixels per screen unit (CSS px, dp): `displayMetrics.density`
     * for a view's canvas. [DrawPrimitive.FrameName] labels keep a constant
     * size in screen units, whatever the zoom.
     */
    var screenDensity: Float = 1f

    // Canvas pixels per scene unit of the view of the current draw call:
    // what a frame name's screen units are drawn against.
    private var viewScale = 1f
    private val path = Path()
    private val clipPath = Path()
    private val rectF = RectF()
    private val cropSrc = RectF()
    private val matrix = Matrix()

    /**
     * Paints [list], drawing every primitive; [drawBackground] fills the
     * whole canvas clip with its background color first. For a list redrawn
     * frame after frame, [drawCached] is faster.
     *
     * [view] is the view transform already applied to [canvas] (scene to
     * canvas pixels); frame-name labels take their size on screen from it.
     * When null, the canvas's own matrix is used, which a hardware canvas
     * may not report reliably.
     */
    fun draw(canvas: Canvas, list: DisplayList, drawBackground: Boolean = true, view: Matrix? = null) {
        setViewScale(canvas, view)
        if (drawBackground) canvas.drawColor(CssColor.parse(list.backgroundColor, 0xFFFFFFFF.toInt()))
        for (item in list.items) drawItemWith(canvas, item, null)
    }

    /** Paints [item] as [draw] does. */
    fun drawItem(canvas: Canvas, item: DisplayItem, view: Matrix? = null) {
        setViewScale(canvas, view)
        drawItemWith(canvas, item, null)
    }

    /** Sets [viewScale] from [view], or from [canvas]'s matrix without one. */
    private fun setViewScale(canvas: Canvas, view: Matrix?) {
        @Suppress("DEPRECATION")
        val s = ItemBitmapCache.scaleOf(view ?: canvas.matrix, viewValues)
        viewScale = if (s > 0f && s.isFinite()) s else 1f
    }

    /**
     * Paints [item]: its frame clip, transform, clip-out and opacity layer
     * around its primitives, or around [picture] (the primitives recorded by
     * [record]) when given.
     */
    private fun drawItemWith(canvas: Canvas, item: DisplayItem, picture: Picture?) {
        if (item.opacity <= 0.0) return
        val count = canvas.save()
        try {
            item.frameClip?.let { canvas.clipPath(frameClipPath(it, clipPath)) }
            val t = item.transform
            canvas.translate(t.x.toFloat(), t.y.toFloat())
            if (t.angle != 0.0) {
                canvas.rotate(Math.toDegrees(t.angle).toFloat(), t.cx.toFloat(), t.cy.toFloat())
            }
            item.clipOut?.let {
                rectF.set(it.x.toFloat(), it.y.toFloat(), (it.x + it.width).toFloat(), (it.y + it.height).toFloat())
                canvas.clipOutRect(rectF)
            }
            if (item.opacity < 1.0) {
                canvas.saveLayerAlpha(null, (item.opacity * 255).roundToInt().coerceIn(0, 255))
            }
            if (picture != null) canvas.drawPicture(picture) else drawPrimitives(canvas, item.primitives)
        } finally {
            canvas.restoreToCount(count)
        }
    }

    /** Draws [primitives] in local coordinates: what an item's picture holds. */
    private fun drawPrimitives(canvas: Canvas, primitives: List<DrawPrimitive>) {
        for (p in primitives) {
            when (p) {
                is DrawPrimitive.Path -> drawPath(canvas, p)
                is DrawPrimitive.Text -> drawText(canvas, p)
                is DrawPrimitive.Image -> drawImage(canvas, p)
                is DrawPrimitive.FrameName -> drawFrameName(canvas, p)
            }
        }
    }

    /**
     * What [drawCached] knows of one item's primitives: whether they may be
     * recorded, and their recording once made.
     */
    private class CacheEntry(val cacheable: Boolean) {
        var picture: Picture? = null
    }

    // The entries of the items [drawCached] drew last, by the identity of
    // their primitives list; [spare] is the map the next draw fills, so that
    // entries of items not drawn again are dropped without a scan.
    private var cache = IdentityHashMap<List<DrawPrimitive>, CacheEntry>()
    private var spare = IdentityHashMap<List<DrawPrimitive>, CacheEntry>()

    /** How many items [drawCached] holds a recording of (for tests and stats). */
    val cachedPictures: Int get() = cache.values.count { it.picture != null }

    /**
     * Paints [list] as [draw] does, with the same pixels, but replays each
     * item's primitives from an [android.graphics.Picture] recorded the
     * second time the item is drawn, as long as it stays the same object.
     * Meant for the lists of a [DisplayListMirror], which keeps unchanged
     * items as they were: drawing one then costs a picture replay instead of
     * building its paths and paints again in Kotlin. Lists made afresh by
     * `doc.displayList` hold new objects every time, so nothing is replayed
     * from them, and [draw] is the cheaper way to paint them.
     *
     * The frame clip, transform, clip-out and opacity layer are applied
     * around the picture as [draw] applies them around the primitives, so an
     * item that only moved could keep its picture; but a changed item comes
     * from the session as a new object with a new primitives list, and is
     * recorded again.
     *
     * - **Keying:** by the identity of the item's `primitives` list, the part
     *   a picture records. An item is recorded on its second draw, not its
     *   first, so an item that changes every frame (the one being dragged)
     *   is drawn directly and never pays for a recording.
     * - **Images:** items with an [DrawPrimitive.Image] are never recorded.
     *   [images] is asked for the bitmap on every draw, and a source may
     *   have none yet (still loading) or swap it; a picture would keep what
     *   it saw when recorded. Images are one bitmap draw each, so a picture
     *   would save little anyway.
     * - **Frame names:** items with a [DrawPrimitive.FrameName] are never
     *   recorded either: the label keeps its size on screen, so it depends
     *   on the zoom, which a picture would freeze.
     * - **Bounds:** after each call the cache holds only the items of [list]:
     *   those that left it (deleted, changed, or culled from the viewport)
     *   are dropped. Draw one list per renderer; alternating lists would
     *   record each again. [clearCache] drops everything.
     */
    fun drawCached(canvas: Canvas, list: DisplayList, drawBackground: Boolean = true, view: Matrix? = null) {
        setViewScale(canvas, view)
        if (drawBackground) canvas.drawColor(CssColor.parse(list.backgroundColor, 0xFFFFFFFF.toInt()))
        val next = spare
        for (item in list.items) {
            val primitives = item.primitives
            val known = cache[primitives]
            if (known == null) {
                // first sight: draw directly, record next time
                if (item.opacity > 0.0) next[primitives] = CacheEntry(
                    primitives.none { it is DrawPrimitive.Image || it is DrawPrimitive.FrameName },
                )
                drawItemWith(canvas, item, null)
                continue
            }
            next[primitives] = known
            if (known.cacheable && known.picture == null && item.opacity > 0.0) known.picture = record(primitives)
            drawItemWith(canvas, item, known.picture)
        }
        cache.clear()
        spare = cache
        cache = next
    }

    /** Drops every recording [drawCached] made and every bitmap [drawBitmaps] made. */
    fun clearCache() {
        cache.clear()
        spare.clear()
        bitmapCache.clear()
    }

    /**
     * The bitmaps of [drawBitmaps]. [maxBitmapPixels] bounds them all
     * together (atlas pages and bitmaps of their own; default 16,777,216, so
     * 64 MB); beyond it, items are drawn directly. Changing it clears them.
     */
    var maxBitmapPixels: Long = ItemBitmapCache.AREA_LIMIT
        set(value) {
            field = value
            bitmapCache = ItemBitmapCache(ItemBitmapCache.AREA_LIMIT, value)
        }
    private var bitmapCache = ItemBitmapCache(ItemBitmapCache.AREA_LIMIT, maxBitmapPixels)

    /** How many items [drawBitmaps] holds a bitmap of (for tests and stats). */
    val cachedBitmaps: Int get() = bitmapCache.bitmaps

    /** The pixels [drawBitmaps] has allocated: atlas pages and bitmaps of their own. */
    val bitmapPixels: Long get() = bitmapCache.pixels

    /** The atlas pages [drawBitmaps] has allocated. */
    val bitmapPages: Int get() = bitmapCache.pageCount

    private val viewValues = FloatArray(9)
    private val blitPaint = Paint()
    private val blitMatrix = Matrix()
    private val blitPoint = FloatArray(2)

    /**
     * Paints [list] as [draw] does, drawing unchanged items from bitmaps made
     * at the current zoom: upstream's `elementWithCanvasCache`
     * (`renderElement.ts`), the web renderer's `ItemBitmapCache`. Zoomed out,
     * a scene of thousands of elements has too many path commands to
     * rasterize every frame, and its bitmaps are small.
     *
     * The canvas must already have the view transform applied, and [view]
     * must be that transform (scene to the canvas's pixels): a hardware
     * canvas doesn't report its matrix reliably.
     *
     * - **When:** as [drawCached], an item (keyed by the identity of its
     *   primitives list, so use a [DisplayListMirror]) is drawn directly the
     *   first time and from a bitmap from its second draw at the same scale.
     *   The element being dragged, new every frame, never makes one; upstream
     *   makes one per frame.
     * - **Zoom:** a bitmap made at another scale is made again, unless
     *   [zooming], when it is drawn scaled (upstream's `shouldCacheIgnoreZoom`).
     *   Pass `zooming = true` during a pinch, and redraw with `false` once it
     *   has been still for a moment (upstream waits 300 ms).
     * - **Pixels:** unrotated and right-angle items are drawn on whole pixels
     *   without filtering (upstream's `canSnapElement`), from a bitmap made
     *   with its origin on a pixel of the view at that moment. A still view
     *   is then the direct drawing pixel for pixel; fractional pans move items
     *   by up to half a pixel. Other angles are drawn filtered.
     * - **Opacity** applies to the bitmap as a whole, as [draw]'s layer does.
     * - **Images:** items with an image are always drawn directly.
     * - **Frame names:** items with a [DrawPrimitive.FrameName] are always
     *   drawn directly: the label keeps its size on screen, and a bitmap
     *   (drawn scaled while [zooming]) would scale it.
     * - **Memory:** bitmaps up to 512 px share 2048 px atlas pages; at most
     *   [maxBitmapPixels] in all. After each call only the items of [list]
     *   keep theirs. Draw one list per renderer.
     *
     * DEVIATION: upstream snaps a bound label to its container's pixel grid;
     * here each item is snapped on its own.
     */
    fun drawBitmaps(
        canvas: Canvas,
        list: DisplayList,
        view: Matrix,
        zooming: Boolean = false,
        drawBackground: Boolean = true,
    ) {
        if (drawBackground) canvas.drawColor(CssColor.parse(list.backgroundColor, 0xFFFFFFFF.toInt()))
        val scale = ItemBitmapCache.scaleOf(view, viewValues)
        viewScale = if (scale > 0f && scale.isFinite()) scale else 1f
        val bitmaps = bitmapCache
        if (scale > 0f && scale.isFinite()) {
            // every new bitmap first, so that no page is written after a draw
            // from it was recorded
            for (item in list.items) {
                bitmaps.prepare(item, view, scale, zooming, ::paintBounds, ::drawPrimitives)
            }
        }
        for (item in list.items) {
            val e = if (scale > 0f && scale.isFinite()) bitmaps.usable(item, scale, zooming) else null
            if (e == null) drawItemWith(canvas, item, null) else blit(canvas, item, e, view, scale, zooming)
        }
        bitmaps.retain(list.items)
    }

    /** Draws [item] from its bitmap: [drawItem]'s clips and transform around one `drawBitmap`. */
    private fun blit(
        canvas: Canvas,
        item: DisplayItem,
        e: ItemBitmapCache.Entry,
        view: Matrix,
        scale: Float,
        zooming: Boolean,
    ) {
        val source = e.source ?: return
        val count = canvas.save()
        try {
            item.frameClip?.let { canvas.clipPath(frameClipPath(it, clipPath)) }
            val t = item.transform
            canvas.translate(t.x.toFloat(), t.y.toFloat())
            if (t.angle != 0.0) {
                canvas.rotate(Math.toDegrees(t.angle).toFloat(), t.cx.toFloat(), t.cy.toFloat())
            }
            item.clipOut?.let {
                rectF.set(it.x.toFloat(), it.y.toFloat(), (it.x + it.width).toFloat(), (it.y + it.height).toFloat())
                canvas.clipOutRect(rectF)
            }
            val snap = !zooming && ItemBitmapCache.isRightAngle(t.angle)
            if (snap) {
                // upstream's drawElementFromCanvas: the bitmap's origin on a
                // whole pixel, at its own resolution unfiltered (a 1:1 copy)
                val shift = bitmapCache.pixelPhase(view, item, e.dst.left, e.dst.top)
                canvas.translate(-shift[0], -shift[1])
            }
            blitPaint.isFilterBitmap = !(snap && e.scale == scale)
            blitPaint.isAntiAlias = !snap
            blitPaint.alpha = (item.opacity * 255).roundToInt().coerceIn(0, 255)
            canvas.drawBitmap(source, e.src, e.dst, blitPaint)
        } finally {
            canvas.restoreToCount(count)
        }
    }

    private val boundsPath = Path()
    private val boundsRect = RectF()

    /**
     * What [item] paints, in local coordinates, with the margin to add for
     * strokes (twice the widest: miter joins at limit 4) and glyph overhang
     * (half the font size, upstream's `getCanvasPadding`): path control
     * points, text from its runs' advances, image rectangles. Null when it
     * paints nothing.
     */
    private fun paintBounds(item: DisplayItem): ItemBitmapCache.Bounds? {
        val r = RectF()
        var any = false
        var pad = 0f
        fun add(b: RectF) {
            if (!any) r.set(b) else r.union(b)
            any = true
        }
        for (p in item.primitives) {
            when (p) {
                is DrawPrimitive.Path -> {
                    if (p.commands.isEmpty()) continue
                    toPath(p.commands, boundsPath).computeBounds(boundsRect, true)
                    p.stroke?.let { if (it.width > 0) pad = maxOf(pad, (2 * it.width).toFloat()) }
                    add(boundsRect)
                }
                is DrawPrimitive.Text -> {
                    if (p.text.isEmpty()) continue
                    textPaint.textSize = p.fontSize.toFloat()
                    var total = 0f
                    for (run in fonts.runs(p.text, p.fontFamily)) {
                        textPaint.typeface = run.typeface
                        total += advance(textPaint, run.text, p.rtl)
                    }
                    val x = p.x.toFloat()
                    val left = when (p.anchor) {
                        TextAnchor.MIDDLE -> x - total / 2
                        TextAnchor.START -> if (p.rtl) x - total else x
                        TextAnchor.END -> if (p.rtl) x else x - total
                    }
                    val size = p.fontSize.toFloat()
                    boundsRect.set(left, p.y.toFloat() - 1.5f * size, left + total, p.y.toFloat() + 0.6f * size)
                    pad = maxOf(pad, size / 2)
                    add(boundsRect)
                }
                is DrawPrimitive.Image -> {
                    boundsRect.set(p.x.toFloat(), p.y.toFloat(), (p.x + p.width).toFloat(), (p.y + p.height).toFloat())
                    add(boundsRect)
                }
                // never in a bitmap (ItemBitmapCache.cacheable)
                is DrawPrimitive.FrameName -> continue
            }
        }
        if (!any || !(r.left + r.top + r.right + r.bottom).isFinite()) return null
        return ItemBitmapCache.Bounds(r, pad)
    }

    /**
     * [primitives], drawn in local coordinates, as a picture.
     *
     * The picture's size is only its cull rectangle, which can't reach
     * negative coordinates where primitives often are (a line drawn up and
     * left, a rough stroke overshooting 0). Android's canvases (bitmap and
     * hardware) play a picture back op by op without culling it
     * (`SkiaCanvas::drawPicture` → `SkPicture::playback`), which
     * PictureCacheTest checks with content at negative coordinates only.
     */
    private fun record(primitives: List<DrawPrimitive>): Picture {
        val picture = Picture()
        val canvas = picture.beginRecording(PICTURE_CULL, PICTURE_CULL)
        try {
            drawPrimitives(canvas, primitives)
        } finally {
            picture.endRecording()
        }
        return picture
    }

    private fun drawPath(canvas: Canvas, p: DrawPrimitive.Path) {
        toPath(p.commands, path)
        val clipCount = p.clip?.let { c ->
            val n = canvas.save()
            canvas.clipPath(toPath(c, clipPath))
            n
        }
        p.fill?.let { fill(canvas, path, it) }
        p.stroke?.let { stroke(canvas, path, it) }
        clipCount?.let { canvas.restoreToCount(it) }
    }

    private fun fill(canvas: Canvas, path: Path, f: DrawFill) {
        path.fillType = if (f.rule == FillRule.EVEN_ODD) Path.FillType.EVEN_ODD else Path.FillType.WINDING
        fillPaint.color = withAlpha(CssColor.parse(f.color), f.alpha)
        if (fillPaint.alpha == 0) return
        canvas.drawPath(path, fillPaint)
    }

    private fun stroke(canvas: Canvas, path: Path, s: DrawStroke) {
        strokePaint.color = withAlpha(CssColor.parse(s.color), s.alpha)
        if (strokePaint.alpha == 0 || s.width <= 0.0) return
        strokePaint.strokeWidth = s.width.toFloat()
        strokePaint.pathEffect = dashEffect(s.dash)
        canvas.drawPath(path, strokePaint)
    }

    private val dashCache = HashMap<List<Double>, DashPathEffect?>()

    /** Canvas `setLineDash` semantics: an odd list is repeated; invalid or all-zero lists draw solid. */
    private fun dashEffect(dash: List<Double>): DashPathEffect? = dashCache.getOrPut(dash) {
        if (dash.isEmpty() || dash.any { it < 0 || it.isNaN() || it.isInfinite() } || dash.sum() <= 0.0) {
            null
        } else {
            val d = if (dash.size % 2 == 1) dash + dash else dash
            DashPathEffect(FloatArray(d.size) { d[it].toFloat() }, 0f)
        }
    }

    private fun drawText(canvas: Canvas, p: DrawPrimitive.Text) {
        if (p.text.isEmpty()) return
        textPaint.color = CssColor.parse(p.color)
        textPaint.textSize = p.fontSize.toFloat()
        val runs = fonts.runs(p.text, p.fontFamily)
        val widths = FloatArray(runs.size)
        var total = 0f
        runs.forEachIndexed { i, r ->
            textPaint.typeface = r.typeface
            widths[i] = advance(textPaint, r.text, p.rtl)
            total += widths[i]
        }
        // SVG text-anchor is relative to the writing direction: for
        // right-to-left text, "start" is the right edge and "end" the left.
        val x = p.x.toFloat()
        val left = when (p.anchor) {
            TextAnchor.MIDDLE -> x - total / 2
            TextAnchor.START -> if (p.rtl) x - total else x
            TextAnchor.END -> if (p.rtl) x else x - total
        }
        // runs in visual order: right to left for RTL text
        var cursor = if (p.rtl) left + total else left
        runs.forEachIndexed { i, r ->
            textPaint.typeface = r.typeface
            if (p.rtl) cursor -= widths[i]
            canvas.drawText(r.text, cursor, p.y.toFloat(), textPaint)
            if (!p.rtl) cursor += widths[i]
        }
    }

    /**
     * A frame's name label, in screen units at the anchor: see
     * [DrawPrimitive.FrameName] (crates/excalidraw-crossbuild-ffi/src/render.rs).
     * Upstream draws it as a `<div>` over the canvas
     * (`App.renderFrameNames`), so it isn't rotated and keeps its size
     * whatever the zoom.
     */
    private fun drawFrameName(canvas: Canvas, p: DrawPrimitive.FrameName) {
        // zoom: screen units per scene unit; the item has no scale of its own
        val zoom = viewScale / screenDensity
        if (!(zoom > 0f) || !zoom.isFinite()) return
        val boxWidth = (p.maxWidth * zoom).toFloat()
        val lineHeight = p.lineHeight.toFloat()
        val top = (-p.offsetY - p.lineHeight).toFloat()
        if (!(boxWidth > 0f) || !(lineHeight > 0f)) return
        val count = canvas.save()
        try {
            canvas.translate(p.x.toFloat(), p.y.toFloat())
            // local units to screen units
            canvas.scale(1f / zoom, 1f / zoom)
            canvas.clipRect(0f, top, boxWidth, top + lineHeight)
            if (p.text.isEmpty()) return
            labelPaint.color = CssColor.parse(p.color)
            labelPaint.textSize = p.fontSize.toFloat()
            val shown = fitFrameName(p.text, boxWidth) { labelWidth(it, p.fontFamily) }
            var cursor = 0f
            val y = top + p.baseline.toFloat()
            for (run in fonts.runs(shown, p.fontFamily)) {
                labelPaint.typeface = run.typeface
                canvas.drawText(run.text, cursor, y, labelPaint)
                cursor += advance(labelPaint, run.text)
            }
        } finally {
            canvas.restoreToCount(count)
        }
    }

    /** [text]'s advance in [labelPaint] at its current size, run by run. */
    private fun labelWidth(text: String, fontFamily: String): Float {
        var total = 0f
        for (run in fonts.runs(text, fontFamily)) {
            labelPaint.typeface = run.typeface
            total += advance(labelPaint, run.text)
        }
        return total
    }

    private fun drawImage(canvas: Canvas, p: DrawPrimitive.Image) {
        val bmp = images.bitmap(p.fileId) ?: return
        val count = canvas.save()
        val x = p.x.toFloat()
        val y = p.y.toFloat()
        val w = p.width.toFloat()
        val h = p.height.toFloat()
        if (p.cornerRadius > 0) {
            clipPath.rewind()
            rectF.set(x, y, x + w, y + h)
            val r = p.cornerRadius.toFloat()
            clipPath.addRoundRect(rectF, r, r, Path.Direction.CW)
            canvas.clipPath(clipPath)
        }
        if (p.scaleX != 1.0 || p.scaleY != 1.0) {
            canvas.scale(p.scaleX.toFloat(), p.scaleY.toFloat(), x + w / 2, y + h / 2)
        }
        rectF.set(x, y, x + w, y + h)
        val c = p.crop
        if (c == null) {
            canvas.drawBitmap(bmp, null, rectF, imagePaint)
        } else {
            // The crop is in the natural pixels it was made on, and may fall
            // between the bitmap's pixels (a small image, or a downscaled
            // one): map the exact source rectangle onto the destination, as
            // the canvas `drawImage(img, sx, sy, sw, sh, ...)` does, rather
            // than rounding it to a `Rect` (which can be empty).
            val fx = if (c.naturalWidth > 0) bmp.width / c.naturalWidth else 1.0
            val fy = if (c.naturalHeight > 0) bmp.height / c.naturalHeight else 1.0
            cropSrc.set(
                (c.x * fx).toFloat(), (c.y * fy).toFloat(),
                ((c.x + c.width) * fx).toFloat(), ((c.y + c.height) * fy).toFloat(),
            )
            if (cropSrc.width() > 0f && cropSrc.height() > 0f) {
                canvas.clipRect(rectF)
                matrix.setRectToRect(cropSrc, rectF, Matrix.ScaleToFit.FILL)
                canvas.drawBitmap(bmp, matrix, imagePaint)
            }
        }
        canvas.restoreToCount(count)
    }

    companion object {
        /** The cull size of an item's picture: see [record]. */
        private const val PICTURE_CULL = 1 shl 14

        /** `commands` as an Android path (replacing [into]'s contents). */
        fun toPath(commands: List<PathCommand>, into: Path = Path()): Path {
            into.rewind()
            for (c in commands) when (c) {
                is PathCommand.MoveTo -> into.moveTo(c.x.toFloat(), c.y.toFloat())
                is PathCommand.LineTo -> into.lineTo(c.x.toFloat(), c.y.toFloat())
                is PathCommand.CubicTo -> into.cubicTo(
                    c.x1.toFloat(), c.y1.toFloat(), c.x2.toFloat(), c.y2.toFloat(), c.x.toFloat(), c.y.toFloat(),
                )
                is PathCommand.QuadTo -> into.quadTo(c.x1.toFloat(), c.y1.toFloat(), c.x.toFloat(), c.y.toFloat())
                PathCommand.Close -> into.close()
            }
            return into
        }

        /** The frame's rounded rectangle, rotated about its center, in scene coordinates. */
        fun frameClipPath(c: FrameClip, into: Path = Path()): Path {
            into.rewind()
            val r = RectF(c.x.toFloat(), c.y.toFloat(), (c.x + c.width).toFloat(), (c.y + c.height).toFloat())
            val radius = c.radius.toFloat()
            if (radius > 0) into.addRoundRect(r, radius, radius, Path.Direction.CW) else into.addRect(r, Path.Direction.CW)
            if (c.angle != 0.0) {
                val m = Matrix()
                m.setRotate(Math.toDegrees(c.angle).toFloat(), r.centerX(), r.centerY())
                into.transform(m)
            }
            return into
        }

        /**
         * The exact advance of [text]: Paint.measureText rounds up to whole
         * pixels, which shifts centered and right-aligned text by up to 1px.
         */
        fun advance(paint: Paint, text: String, rtl: Boolean = false): Float =
            paint.getRunAdvance(text, 0, text.length, 0, text.length, rtl, text.length)

        private fun withAlpha(argb: Int, alpha: Double): Int {
            val a = ((argb ushr 24) * alpha.coerceIn(0.0, 1.0)).roundToInt()
            return (a shl 24) or (argb and 0x00FFFFFF)
        }

        /**
         * Approximate local-coordinate bounds of what [item] draws (path
         * control points, text estimated from its length, image rectangles).
         */
        fun localBounds(item: DisplayItem, into: RectF = RectF()): RectF {
            into.setEmpty()
            var first = true
            val b = RectF()
            val tmp = Path()
            for (p in item.primitives) {
                when (p) {
                    is DrawPrimitive.Path -> toPath(p.commands, tmp).computeBounds(b, true)
                    is DrawPrimitive.Text -> {
                        val w = (p.text.length * p.fontSize * 0.55).toFloat()
                        val l = when (p.anchor) {
                            TextAnchor.MIDDLE -> p.x - w / 2
                            TextAnchor.START -> if (p.rtl) p.x - w else p.x
                            TextAnchor.END -> if (p.rtl) p.x else p.x - w
                        }.toFloat()
                        b.set(l, (p.y - p.fontSize).toFloat(), l + w, (p.y + p.fontSize * 0.3).toFloat())
                    }
                    is DrawPrimitive.Image ->
                        b.set(p.x.toFloat(), p.y.toFloat(), (p.x + p.width).toFloat(), (p.y + p.height).toFloat())
                    // the label box at zoom 1 (its height is in screen units)
                    is DrawPrimitive.FrameName -> b.set(
                        p.x.toFloat(), (p.y - p.offsetY - p.lineHeight).toFloat(),
                        (p.x + p.maxWidth).toFloat(), (p.y - p.offsetY).toFloat(),
                    )
                }
                if (first) into.set(b) else into.set(
                    minOf(into.left, b.left), minOf(into.top, b.top), maxOf(into.right, b.right), maxOf(into.bottom, b.bottom),
                )
                first = false
            }
            return into
        }

        /** [item]'s local-to-scene matrix (its transform). */
        fun itemMatrix(item: DisplayItem, into: Matrix = Matrix()): Matrix {
            val t = item.transform
            into.reset()
            if (t.angle != 0.0) into.setRotate(Math.toDegrees(t.angle).toFloat(), t.cx.toFloat(), t.cy.toFloat())
            into.postTranslate(t.x.toFloat(), t.y.toFloat())
            return into
        }

        /**
         * The topmost item whose drawing covers scene point ([x], [y]), within
         * [tolerance] scene units. Approximate: tests the item's local bounds,
         * not its outline. The FFI has no hit test, so apps need something
         * like this.
         */
        fun hitTest(list: DisplayList, x: Double, y: Double, tolerance: Double = 4.0): DisplayItem? {
            val bounds = RectF()
            val m = Matrix()
            val inv = Matrix()
            val pt = FloatArray(2)
            for (item in list.items.asReversed()) {
                itemMatrix(item, m).invert(inv)
                pt[0] = x.toFloat(); pt[1] = y.toFloat()
                inv.mapPoints(pt)
                localBounds(item, bounds)
                if (item.primitives.isEmpty()) continue
                bounds.inset(-tolerance.toFloat(), -tolerance.toFloat())
                if (bounds.contains(pt[0], pt[1])) return item
            }
            return null
        }
    }
}
