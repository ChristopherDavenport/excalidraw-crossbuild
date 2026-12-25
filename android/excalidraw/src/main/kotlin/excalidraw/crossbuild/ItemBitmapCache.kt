package excalidraw.crossbuild

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.Rect
import android.graphics.RectF
import uniffi.excalidraw_crossbuild_ffi.DisplayItem
import uniffi.excalidraw_crossbuild_ffi.DrawPrimitive
import java.util.IdentityHashMap
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.sqrt

/**
 * Bitmaps of display items at the current zoom, so that redrawing an
 * unchanged item is one `drawBitmap`: upstream's `elementWithCanvasCache`
 * (`packages/element/src/renderElement.ts`, `generateElementWithCanvas`,
 * `generateElementCanvas`, `drawElementFromCanvas`, `canSnapElement`), as
 * the web renderer's `ItemBitmapCache` (canvas-renderer.ts) does it. Used by
 * [ExcalidrawCanvasRenderer.drawBitmaps]; see there for the rules.
 *
 * Small bitmaps share [PAGE_SIZE] px atlas pages, larger ones get a bitmap
 * of their own. A hardware canvas uploads each distinct bitmap as a texture,
 * so thousands of small ones would each cost an upload and a texture; a few
 * pages cost a few. A frame makes its new bitmaps before drawing any
 * ([prepare], then [draw]), so a page is never written after a draw from it
 * was recorded in the same frame.
 *
 * Keyed, as [ExcalidrawCanvasRenderer.drawCached], by the identity of the
 * item's `primitives` list, which is what a bitmap holds.
 */
internal class ItemBitmapCache(
    private val maxItemPixels: Long,
    private val maxTotalPixels: Long,
) {
    /** A bitmap of an item, or a note that the item was drawn once directly. */
    class Entry(var forScale: Float) {
        /** Where the bitmap is: on [page], or in [own]; neither until made. */
        var page: AtlasPage? = null
        var own: Bitmap? = null
        /** The bitmap's pixels in its source. */
        val src = Rect()
        /** Bitmap pixels per scene unit: [forScale], unless capped. */
        var scale = forScale
        /** The bitmap's rectangle in the item's local coordinates. */
        val dst = RectF()
        val source: Bitmap? get() = page?.bitmap ?: own
    }

    /**
     * A bitmap holding many item bitmaps, packed in shelves (rows): a shelf
     * is opened at the bottom for a bitmap no other shelf fits. Space is
     * reused only once every bitmap on the page is gone.
     */
    class AtlasPage {
        val bitmap: Bitmap = Bitmap.createBitmap(PAGE_SIZE, PAGE_SIZE, Bitmap.Config.ARGB_8888)
        val canvas = Canvas(bitmap)
        private val shelves = ArrayList<IntArray>() // y, height, next x
        private var bottom = 0
        var live = 0L
        val entries: MutableSet<Entry> = java.util.Collections.newSetFromMap(IdentityHashMap())

        fun allocate(width: Int, height: Int): Pair<Int, Int>? {
            val w = width + GUTTER
            val h = height + GUTTER
            for (s in shelves) {
                // a shelf of about this height, so short bitmaps don't waste tall ones
                if (s[1] >= h && s[1] <= h * 1.5 + 8 && s[2] + w <= PAGE_SIZE) {
                    val x = s[2]
                    s[2] += w
                    return x to s[0]
                }
            }
            if (bottom + h > PAGE_SIZE || w > PAGE_SIZE) return null
            shelves += intArrayOf(bottom, h, w)
            bottom += h
            return 0 to bottom - h
        }

        fun reset() {
            shelves.clear()
            bottom = 0
            live = 0
            entries.clear()
        }
    }

    private var entries = IdentityHashMap<List<DrawPrimitive>, Entry>()
    private var spare = IdentityHashMap<List<DrawPrimitive>, Entry>()
    private val pages = ArrayList<AtlasPage>()
    private var total = 0L

    val bitmaps: Int get() = entries.values.count { it.source != null }
    val pixels: Long get() = total
    val pageCount: Int get() = pages.size

    fun clear() {
        entries.clear()
        spare.clear()
        pages.clear()
        total = 0
    }

    /** The bitmap entry [draw] can use for [item], if any. */
    fun usable(item: DisplayItem, scale: Float, zooming: Boolean): Entry? {
        val e = entries[item.primitives] ?: return null
        return if (e.source != null && (e.forScale == scale || zooming)) e else null
    }

    /**
     * Makes what [item] needs before a frame drawn with [view] (scene to
     * canvas pixels, of scale [scale]): notes an item seen for the first
     * time, and makes a bitmap on its second sight at a scale, or again at a
     * new scale unless [zooming]. [rasterize] draws primitives.
     */
    fun prepare(
        item: DisplayItem,
        view: Matrix,
        scale: Float,
        zooming: Boolean,
        bounds: (DisplayItem) -> Bounds?,
        rasterize: (Canvas, List<DrawPrimitive>) -> Unit,
    ) {
        val primitives = item.primitives
        val known = entries[primitives]
        if (known == null) {
            if (cacheable(item)) entries[primitives] = Entry(scale)
            return
        }
        if (zooming) return
        if (if (known.source != null) known.forScale != scale else known.forScale == scale) {
            make(item, known, view, scale, bounds, rasterize)
        } else if (known.source == null) {
            known.forScale = scale
        }
    }

    /** Keeps only the entries of [items] (the list just drawn). */
    fun retain(items: List<DisplayItem>) {
        val next = spare
        for (item in items) entries[item.primitives]?.let { next[item.primitives] = it }
        for ((primitives, e) in entries) if (!next.containsKey(primitives)) release(e)
        entries.clear()
        spare = entries
        entries = next
    }

    /** What an item paints, in local coordinates, and the margin around it. */
    class Bounds(val rect: RectF, val pad: Float)

    private fun release(e: Entry) {
        val page = e.page
        if (page != null) {
            page.live -= e.src.width().toLong() * e.src.height()
            page.entries.remove(e)
            if (page.entries.isEmpty()) dropPage(page)
        } else if (e.own != null) {
            total -= e.src.width().toLong() * e.src.height()
        }
        e.page = null
        e.own = null
    }

    private fun dropPage(page: AtlasPage) {
        page.reset()
        if (pages.size > 1) {
            pages.remove(page)
            total -= PAGE_PIXELS
        }
    }

    private fun place(w: Int, h: Int): Triple<AtlasPage, Int, Int>? {
        for (page in pages) page.allocate(w, h)?.let { return Triple(page, it.first, it.second) }
        val page: AtlasPage
        if (total + PAGE_PIXELS <= maxTotalPixels) {
            page = AtlasPage()
            pages += page
            total += PAGE_PIXELS
        } else {
            // the emptiest page: its bitmaps are made again when next drawn
            page = pages.minByOrNull { it.live } ?: return null
            for (e in page.entries) e.page = null
            page.reset()
        }
        return page.allocate(w, h)?.let { Triple(page, it.first, it.second) }
    }

    private fun make(
        item: DisplayItem,
        e: Entry,
        view: Matrix,
        scale: Float,
        bounds: (DisplayItem) -> Bounds?,
        rasterize: (Canvas, List<DrawPrimitive>) -> Unit,
    ) {
        release(e)
        e.forScale = scale
        val b = bounds(item) ?: return
        val pad = b.pad + 2f / scale
        val w = b.rect.width() + 2 * pad
        val h = b.rect.height() + 2 * pad
        if (!(w > 0f && h > 0f) || w.isInfinite() || h.isInfinite()) return
        var s = scale
        if (w * s > WIDTH_HEIGHT_LIMIT || h * s > WIDTH_HEIGHT_LIMIT) s = min(WIDTH_HEIGHT_LIMIT / w, WIDTH_HEIGHT_LIMIT / h)
        if (w.toDouble() * h * s * s > maxItemPixels) s = sqrt(maxItemPixels / (w.toDouble() * h)).toFloat()
        val cw = max(1, ceil(w * s).toInt())
        val ch = max(1, ceil(h * s).toInt())
        var x = b.rect.left - pad
        var y = b.rect.top - pad
        if (s == scale && isRightAngle(item.transform.angle)) {
            // Put the bitmap's origin on a whole pixel of this view, so that
            // its snapped blit is the direct drawing, pixel for pixel. The
            // view's fractional pans move it by up to half a pixel. Upstream
            // rasterizes at whatever phase the element has.
            val shift = pixelPhase(view, item, x, y)
            x -= shift[0]
            y -= shift[1]
        }
        val canvas: Canvas
        var sx = 0
        var sy = 0
        if (cw <= MAX_ATLAS_SIDE && ch <= MAX_ATLAS_SIDE) {
            val (page, px, py) = place(cw, ch) ?: return
            sx = px
            sy = py
            canvas = page.canvas
            e.page = page
            page.live += cw.toLong() * ch
            page.entries += e
        } else {
            if (total + cw.toLong() * ch > maxTotalPixels) return
            val own = Bitmap.createBitmap(cw, ch, Bitmap.Config.ARGB_8888)
            e.own = own
            canvas = Canvas(own)
            total += cw.toLong() * ch
        }
        val count = canvas.save()
        try {
            if (e.page != null) {
                // the slot may hold an evicted bitmap; nothing drawn may leave it
                canvas.clipRect(sx, sy, sx + cw, sy + ch)
                canvas.drawColor(Color.TRANSPARENT, PorterDuff.Mode.CLEAR)
            }
            canvas.translate(sx.toFloat(), sy.toFloat())
            canvas.scale(s, s)
            canvas.translate(-x, -y)
            // the item's opacity is applied when the bitmap is drawn
            rasterize(canvas, item.primitives)
        } finally {
            canvas.restoreToCount(count)
        }
        e.src.set(sx, sy, sx + cw, sy + ch)
        e.scale = s
        e.dst.set(x, y, x + cw / s, y + ch / s)
    }

    private val m = Matrix()
    private val values = FloatArray(9)
    private val pt = FloatArray(2)
    private val shift = FloatArray(2)

    /**
     * The local offset that moves local point ([x], [y]) of [item] onto the
     * nearest whole pixel under [view]: (device − rounded) through the inverse
     * of the item's linear part.
     */
    fun pixelPhase(view: Matrix, item: DisplayItem, x: Float, y: Float): FloatArray {
        ExcalidrawCanvasRenderer.itemMatrix(item, m)
        m.postConcat(view)
        pt[0] = x
        pt[1] = y
        m.mapPoints(pt)
        val ex = pt[0] - pt[0].roundToInt()
        val ey = pt[1] - pt[1].roundToInt()
        m.getValues(values)
        val a = values[Matrix.MSCALE_X]
        val c = values[Matrix.MSKEW_X]
        val b = values[Matrix.MSKEW_Y]
        val d = values[Matrix.MSCALE_Y]
        val det = a * d - b * c
        if (det == 0f || det.isNaN() || det.isInfinite()) {
            shift[0] = 0f
            shift[1] = 0f
        } else {
            shift[0] = (d * ex - c * ey) / det
            shift[1] = (a * ey - b * ex) / det
        }
        return shift
    }

    companion object {
        /** Upstream's canvas limits (`cappedElementCanvasSize`). */
        const val AREA_LIMIT = 16_777_216L
        const val WIDTH_HEIGHT_LIMIT = 32_767f
        const val PAGE_SIZE = 2048
        const val PAGE_PIXELS = PAGE_SIZE.toLong() * PAGE_SIZE
        /** Bitmaps wider or taller than this get a bitmap of their own. */
        const val MAX_ATLAS_SIDE = 512
        /** Transparent pixels between bitmaps on a page, so filtering doesn't bleed. */
        const val GUTTER = 2

        /**
         * Items with images are drawn directly (their bitmaps load later), and
         * so are frame names (constant size on screen: a bitmap would scale them).
         */
        fun cacheable(item: DisplayItem): Boolean {
            val t = item.transform
            if (item.opacity <= 0.0 || !(t.x + t.y + t.angle + t.cx + t.cy).isFinite()) return false
            return item.primitives.none { it is DrawPrimitive.Image || it is DrawPrimitive.FrameName }
        }

        /** Upstream's `isRightAngleRads`: |sin 2θ| < PRECISION (1e-4). */
        fun isRightAngle(angle: Double): Boolean = abs(sin(2 * angle)) < 1e-4

        /** Pixels per scene unit of [view] (no skew). */
        fun scaleOf(view: Matrix, values: FloatArray = FloatArray(9)): Float {
            view.getValues(values)
            return hypot(values[Matrix.MSCALE_X], values[Matrix.MSKEW_Y])
        }
    }
}
